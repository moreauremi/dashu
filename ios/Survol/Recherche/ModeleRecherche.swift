import Observation
import SurvolKit
import SwiftUI

/// La recherche. Ce que l'app a déjà répond à chaque lettre ; pour les notes et les fichiers, le serveur complète à la suite
/// quand la frappe s'arrête, sans déplacer ce qui est à l'écran. Rien de ce qui est tapé n'est enregistré (`ClientAPI` ne garde pas une demande avec `q`).
@Observable @MainActor
final class ModeleRecherche {
    struct Question: Equatable {
        let mots: [String]
        let espace: String

        var utile: Bool { !mots.isEmpty }
    }

    /// Par groupe.
    static let plafond = 20

    var texte = ""
    /// Ce que le serveur a trouvé, gardé d'une lettre à l'autre.
    private var notesDuServeur: [ResumeNote] = []
    private var fichiersDuServeur: [Fichier] = []
    /// Les plus récents, lus une fois en ouvrant la recherche.
    private var notesRecentes: [ResumeNote] = []
    private var fichiersRecents: [Fichier] = []
    private(set) var horsLigne = false
    private(set) var erreur: ErreurSurvol?
    /// La question à laquelle le serveur a répondu.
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
        async let lesNotes: Void = lireLesRecents("/notes") { self.notesRecentes = $0 }
        async let lesFichiers: Void = lireLesRecents("/files") { self.fichiersRecents = $0 }
        _ = await (lesTaches, lesEvenements, lesNotes, lesFichiers)
    }

    /// La copie de l'iPhone, puis le serveur. Un échec ne se dit pas ici : la recherche le dira.
    private func lireLesRecents<T: Codable & Sendable>(_ chemin: String, _ ranger: @MainActor ([T]) -> Void) async {
        var query = ["limit": "100"]
        if espaces.slug != EspaceActif.ensemble { query["space"] = espaces.slug }
        let flux: AsyncThrowingStream<Lu<[T]>, Error> = session.client.lire(chemin, query)
        do { for try await lu in flux { ranger(lu.valeur) } } catch { session.noter(error) }
    }

    /// Les notes déjà là d'abord, puis celles que le serveur ajoute.
    var notes: [ResumeNote] {
        let question = self.question
        guard question.utile else { return [] }
        let ici = notesRecentes.filter { Recherche.correspond(question.mots, [$0.title, $0.excerpt]) }
        // Le serveur cherche dans tout le texte : sa réponse reste le temps d'en préciser la question, sans clignoter.
        let precise = question.mots.joined(separator: " ").hasPrefix(repondue?.mots.joined(separator: " ") ?? " ")
        let trouvees = precise && repondue?.espace == question.espace ? notesDuServeur : []
        return Array(Recherche.completer(ici, avec: trouvees).filter { espaces.montre($0.space) }.prefix(Self.plafond))
    }

    var fichiers: [Fichier] {
        let question = self.question
        guard question.utile else { return [] }
        let ici = Recherche.completer(fichiersRecents, avec: fichiersDuServeur).filter { Recherche.correspond(question.mots, [$0.name]) }
        return Array(Recherche.completer(ici, avec: repondue == question ? fichiersDuServeur : []).filter { espaces.montre($0.space) }.prefix(Self.plafond))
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
            notesDuServeur = []
            fichiersDuServeur = []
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
        // Sans réseau, il reste ce qui est déjà là.
        let coupe = lesNotes.echec == .horsLigne
        guard !Task.isCancelled else { return }

        // Un module coupé répond 404 : rien à trouver, ce n'est pas une panne.
        if case .refus(code: 404, message: _)? = lesNotes.echec { lesNotes = .success([]) }
        if case .refus(code: 404, message: _)? = lesFichiers.echec { lesFichiers = .success([]) }
        horsLigne = coupe
        notesDuServeur = (try? lesNotes.get()) ?? []
        fichiersDuServeur = (try? lesFichiers.get()) ?? []
        erreur = coupe ? nil : lesNotes.echec ?? lesFichiers.echec
        repondue = question
    }

    private func filtre(_ question: Question) -> [String: String] {
        question.espace == EspaceActif.ensemble ? [:] : ["space": question.espace]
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
