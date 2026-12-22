import Observation
import SurvolKit
import SwiftUI

/// La recherche. Tâches et événements : dans ce que l'app a déjà, à chaque frappe. Notes et fichiers : au serveur,
/// quand la frappe s'arrête. Rien de ce qui est tapé n'est enregistré (`ClientAPI` ne garde pas une demande avec `q`).
@Observable @MainActor
final class ModeleRecherche {
    struct Question: Equatable {
        let mots: [String]
        let espace: String

        /// Une lettre seule trouverait presque tout.
        var utile: Bool { mots.joined().count >= 2 }
    }

    /// Par groupe.
    static let plafond = 20

    var texte = ""
    private(set) var notes: [ResumeNote] = []
    private(set) var fichiers: [Fichier] = []
    private(set) var horsLigne = false
    private(set) var erreur: ErreurSurvol?
    /// La question à laquelle `notes` et `fichiers` répondent.
    private var repondue: Question?

    let taches: ModeleTaches
    let agenda: ModeleAgenda
    @ObservationIgnored private let session: Session
    @ObservationIgnored private let espaces: EspaceActif

    init(session: Session, espaces: EspaceActif, taches: ModeleTaches?, agenda: ModeleAgenda?) {
        self.session = session
        self.espaces = espaces
        self.taches = taches ?? ModeleTaches(session: session, espaces: espaces)
        self.agenda = agenda ?? ModeleAgenda(session: session, espaces: espaces)
    }

    var question: Question { Question(mots: Recherche.mots(texte), espace: espaces.slug) }
    var attend: Bool { question.utile && repondue != question }

    // MARK: Ici

    /// Les tâches et les événements du mois passé, de celui-ci et du suivant.
    func preparer() async {
        async let lesTaches: Void = taches.charger()
        async let lesEvenements: Void = chargerAgenda()
        _ = await (lesTaches, lesEvenements)
    }

    private func chargerAgenda() async {
        let mois = Paris.jour(Date()).premierDuMois
        for decalage in [0, 1, -1] where !Task.isCancelled { await agenda.charger(mois.decale(mois: decalage)) }
    }

    /// Celles à faire d'abord, par échéance.
    var tachesTrouvees: [Tache] {
        let question = self.question
        guard question.utile else { return [] }
        let trouvees = taches.taches.filter { tache in
            let champs: [String] = [tache.title, tache.note] + tache.items.map(\.title)
            return espaces.montre(tache.space) && Recherche.correspond(question.mots, champs)
        }
        return Array(trouvees.sorted { Self.rang($0) < Self.rang($1) }.prefix(Self.plafond))
    }

    private static func rang(_ tache: Tache) -> (Int, Int, Int) {
        (tache.done ? 1 : 0, tache.due_date?.numero ?? .max, tache.id)
    }

    /// Ceux à venir d'abord, du plus proche au plus lointain ; puis les passés, du plus récent au plus ancien.
    var evenementsTrouves: [Evenement] {
        let question = self.question
        guard question.utile else { return [] }
        let maintenant = Horodatage(date: Date())
        let trouves = agenda.evenements(autourDe: maintenant.jour, mois: -1...1).filter {
            Recherche.correspond(question.mots, [$0.title, $0.location])
        }
        let aVenir = trouves.filter { $0.end > maintenant }
        let passes = trouves.filter { $0.end <= maintenant }
        return Array((aVenir + passes.reversed()).prefix(Self.plafond))
    }

    // MARK: Au serveur

    func chercher() async {
        let question = self.question
        guard question.utile else {
            notes = []
            fichiers = []
            erreur = nil
            horsLigne = false
            repondue = question
            return
        }
        // Une demande quand la frappe s'arrête, pas une par lettre.
        try? await Task.sleep(for: .milliseconds(300))
        guard !Task.isCancelled else { return }

        let base = ["limit": String(Self.plafond)].merging(filtre(question)) { _, nouveau in nouveau }
        let query = base.merging(["q": question.mots.joined(separator: " ")]) { _, nouveau in nouveau }
        async let notesLues: Result<[ResumeNote], ErreurSurvol> = lire("/notes", query)
        async let fichiersLus: Result<[Fichier], ErreurSurvol> = lire("/files", query)
        var (lesNotes, lesFichiers) = await (notesLues, fichiersLus)
        let coupe = lesNotes.echec == .horsLigne
        if coupe { lesNotes = await notesGardees(question) }
        guard !Task.isCancelled else { return }

        // Un module coupé répond 404 : rien à trouver, ce n'est pas une panne.
        if case .refus(code: 404, message: _)? = lesNotes.echec { lesNotes = .success([]) }
        if case .refus(code: 404, message: _)? = lesFichiers.echec { lesFichiers = .success([]) }
        horsLigne = coupe
        notes = ((try? lesNotes.get()) ?? []).filter { espaces.montre($0.space) }
        fichiers = ((try? lesFichiers.get()) ?? []).filter { espaces.montre($0.space) }
        erreur = coupe ? nil : lesNotes.echec ?? lesFichiers.echec
        repondue = question
    }

    private func filtre(_ question: Question) -> [String: String] {
        question.espace == EspaceActif.ensemble ? [:] : ["space": question.espace]
    }

    /// Sans réseau : le titre et le début des notes déjà vues.
    private func notesGardees(_ question: Question) async -> Result<[ResumeNote], ErreurSurvol> {
        let query = ["limit": "100"].merging(filtre(question)) { _, nouveau in nouveau }
        let gardees: Result<[ResumeNote], ErreurSurvol> = await lire("/notes", query)
        return gardees.map { notes in
            Array(notes.filter { Recherche.correspond(question.mots, [$0.title, $0.excerpt]) }.prefix(Self.plafond))
        }
    }

    /// La première réponse : le cache s'il existe, sinon le serveur.
    private func lire<T: Codable & Sendable>(_ chemin: String, _ query: [String: String]) async -> Result<[T], ErreurSurvol> {
        do {
            let flux: AsyncThrowingStream<Lu<[T]>, Error> = session.client.lire(chemin, query)
            for try await lu in flux { return .success(lu.valeur) }
            return .success([])
        } catch {
            session.noter(error)
            return .failure((error as? ErreurSurvol) ?? .illisible)
        }
    }
}

private extension Result {
    var echec: Failure? {
        if case .failure(let erreur) = self { erreur } else { nil }
    }
}
