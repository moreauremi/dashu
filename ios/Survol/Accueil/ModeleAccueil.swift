import Observation
import SurvolKit
import SwiftUI

/// L'Accueil réunit les modèles des autres écrans : une tâche cochée ici suit les mêmes règles que dans Tâches.
@Observable @MainActor
final class ModeleAccueil {
    let taches: ModeleTaches
    let agenda: ModeleAgenda

    /// Les notes reçues, par espace demandé : revenir à un espace le montre tout de suite.
    private var parEspace: [String: [ResumeNote]] = [:]
    private(set) var erreurNotes: ErreurSurvol?
    private var notesHorsLigne = false

    @ObservationIgnored private let session: Session
    @ObservationIgnored private let espaces: EspaceActif

    init(session: Session, espaces: EspaceActif) {
        self.session = session
        self.espaces = espaces
        taches = ModeleTaches(session: session, espaces: espaces)
        agenda = ModeleAgenda(session: session, espaces: espaces)
    }

    var horsLigne: Bool { taches.horsLigne || agenda.horsLigne || notesHorsLigne }

    // MARK: Lire

    /// Celles du jour par heure, puis celles en retard, la plus récente d'abord.
    func duJour(_ aujourdhui: Jour) -> [Tache] {
        let ouvertes = taches.colonne(.todo) + taches.colonne(.doing)
        return ouvertes
            .filter { tache in tache.due_date.map { $0 <= aujourdhui } ?? false }
            .sorted { Self.rang($0, aujourdhui) < Self.rang($1, aujourdhui) }
    }

    /// Le soir, ou quand rien n'est à faire aujourd'hui : ce qui vient, dans la semaine.
    func pourEnsuite(_ aujourdhui: Jour) -> (jour: Jour, taches: [Tache])? {
        prochaineEcheance(taches.colonne(.todo) + taches.colonne(.doing), apres: aujourdhui)
    }

    private static func rang(_ tache: Tache, _ aujourdhui: Jour) -> (Int, Int, Int) {
        (tache.due_date?.jours(jusqua: aujourdhui) ?? 0, tache.due_time?.minutes ?? .max, tache.id)
    }

    /// Les dernières modifiées ; absent tant que rien n'est arrivé pour cet espace.
    var notesRecentes: [ResumeNote]? {
        let connues = parEspace[espaces.slug] ?? parEspace[EspaceActif.ensemble] ?? []
        let visibles = connues.filter { espaces.montre($0.space) }
        if visibles.isEmpty, parEspace[espaces.slug] == nil { return nil }
        return Array(visibles.sorted { $0.updated_at > $1.updated_at }.prefix(4))
    }

    // MARK: Charger

    func charger() async {
        async let lesTaches: Void = taches.charger()
        async let lesCours: Void = chargerAgenda()
        async let lesNotes: Void = chargerNotes()
        _ = await (lesTaches, lesCours, lesNotes)
    }

    /// Tirer pour actualiser : le serveur relit aussi les agendas importés.
    func actualiser() async {
        async let lesTaches: Void = taches.charger()
        async let lesCours: Void = actualiserAgenda()
        async let lesNotes: Void = chargerNotes()
        _ = await (lesTaches, lesCours, lesNotes)
    }

    private func actualiserAgenda() async {
        let aujourdhui = Paris.jour(Date())
        agenda.allerA(aujourdhui)
        await agenda.actualiser()
        if !Task.isCancelled { await agenda.charger(aujourdhui.premierDuMois.decale(mois: 1)) }
    }

    /// Le mois suivant aussi : après les vacances, le prochain cours peut y être.
    private func chargerAgenda() async {
        let mois = Paris.jour(Date()).premierDuMois
        await agenda.charger(mois)
        if !Task.isCancelled { await agenda.charger(mois.decale(mois: 1)) }
    }

    /// La même demande que l'écran Notes : les deux partagent le cache.
    private static func demande(_ espace: String) -> [String: String] {
        espace == EspaceActif.ensemble ? ["limit": "100"] : ["limit": "100", "space": espace]
    }

    /// La copie de l'iPhone, avant la première image : l'Accueil s'ouvre rempli. `charger` prend la suite.
    func montrerLaCopie() {
        taches.montrerLaCopie()
        let mois = Paris.jour(Date()).premierDuMois
        agenda.montrerLaCopie(mois)
        agenda.montrerLaCopie(mois.decale(mois: 1))
        if parEspace[espaces.slug] == nil, let lu: Lu<[ResumeNote]> = session.client.enCache("/notes", Self.demande(espaces.slug)) {
            parEspace[espaces.slug] = lu.valeur
        }
    }

    func chargerNotes() async {
        let espace = espaces.slug
        do {
            let flux: AsyncThrowingStream<Lu<[ResumeNote]>, Error> = session.client.lire("/notes", Self.demande(espace))
            for try await lu in flux {
                notesHorsLigne = lu.horsLigne
                erreurNotes = nil
                // La première liste s'affiche d'un coup ; ensuite, une note ajoutée ou partie s'anime.
                if parEspace[espace] != lu.valeur {
                    withAnimation(parEspace[espace] == nil ? nil : .default) { parEspace[espace] = lu.valeur }
                }
            }
        } catch is CancellationError {
            return
        } catch {
            session.noter(error)
            erreurNotes = (error as? ErreurSurvol) ?? .illisible
        }
    }
}

extension ModeleAgenda {
    /// Les événements visibles déjà chargés, du mois `mois.lowerBound` au mois `mois.upperBound` autour de `jour`
    /// (0 : le sien), sans doublon.
    func evenements(autourDe jour: Jour, mois: ClosedRange<Int>) -> [Evenement] {
        var vus = Set<Evenement>()
        for decalage in mois {
            for duJour in grille(jour.premierDuMois.decale(mois: decalage)).values { vus.formUnion(duJour) }
        }
        return vus.sorted { ($0.start, $0.title) < ($1.start, $1.title) }
    }
}
