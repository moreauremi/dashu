import SurvolKit
import SwiftUI

/// Le premier écran : ce qui vient ensuite, les tâches du jour, les dernières notes.
struct EcranAccueil: View {
    let session: Session
    let espaces: EspaceActif

    @State private var modele: ModeleAccueil
    @State private var notesOuvertes: ModeleNotes
    @State private var recherche: ModeleRecherche
    @State private var evenement: Evenement?
    @State private var toutesLesTaches = false
    @Namespace private var espaceDeNoms

    /// Au-delà, les tâches en retard cacheraient les notes.
    private static let tachesMontrees = 8

    init(session: Session, espaces: EspaceActif) {
        self.session = session
        self.espaces = espaces
        let modele = ModeleAccueil(session: session, espaces: espaces)
        let notes = ModeleNotes(session: session, espaces: espaces)
        let recherche = ModeleRecherche(session: session, espaces: espaces, taches: modele.taches, agenda: modele.agenda)
        notes.change = { [weak modele, weak recherche] in
            await modele?.chargerNotes()
            await recherche?.chercher()
        }
        _modele = State(initialValue: modele)
        _notesOuvertes = State(initialValue: notes)
        _recherche = State(initialValue: recherche)
    }

    var body: some View {
        NavigationStack {
            // Chaque minute : le temps restant, le cours suivant, et le jour à minuit.
            TimelineView(.everyMinute) { instant in
                liste(maintenant: instant.date)
                    .navigationSubtitle(sousTitre(Paris.jour(instant.date)))
            }
            .modifier(RecherchePartout(session: session, espaces: espaces, modele: recherche, evenement: $evenement))
            .background(Jeton.fond)
            .navigationTitle("Accueil")
            .choixEspace(espaces)
            .modifier(Ouvertures(
                session: session,
                espaces: espaces,
                taches: modele.taches,
                agenda: modele.agenda,
                notes: notesOuvertes,
                evenement: $evenement,
                espaceDeNoms: espaceDeNoms
            ))
        }
        .overlay(alignment: .bottom) { AvisReunis(taches: modele.taches, agenda: modele.agenda, notes: notesOuvertes) }
        .task(id: Demande(espace: espaces.slug, reveils: session.reveils)) { await modele.charger() }
        .sensoryFeedback(.success, trigger: modele.taches.terminees)
    }

    private struct Demande: Equatable {
        let espace: String
        let reveils: Int
    }

    private func sousTitre(_ jour: Jour) -> String { "\(jour.nomDuJour) \(jour.jourEtMois)" }

    // MARK: La liste

    private func liste(maintenant: Date) -> some View {
        let aujourdhui = Paris.jour(maintenant)
        let echec = echecPartout(aujourdhui)
        return List {
            if echec == nil {
                if montre("calendar") { cours(maintenant: maintenant) }
                if montre("tasks") { taches(aujourdhui) }
                if montre("notes") { notes(aujourdhui) }
            }
        }
        .accessibilityIdentifier("ecran-accueil")
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        // Une seule colonne, à une largeur lisible sur un iPhone Duo ouvert.
        .frame(maxWidth: 700)
        .frame(maxWidth: .infinity)
        .overlay {
            if let echec {
                ContentUnavailableView {
                    Label("Ta journée ne s’affiche pas", systemImage: "wifi.exclamationmark")
                } description: {
                    Text(echec.phrase)
                } actions: {
                    Button("Réessayer") { recharger() }.buttonStyle(.glassProminent)
                }
            }
        }
        .safeAreaBar(edge: .top) { bandeaux }
        .scrollEdgeEffectStyle(.soft, for: .top)
        .refreshable { await modele.actualiser() }
    }

    /// Un module coupé par l'école ou par le compte ne laisse pas de section vide.
    private func montre(_ module: String) -> Bool { espaces.moi?.modules_coupes.contains(module) != true }

    /// Rien n'a pu se charger : un seul message, pas trois.
    private func echecPartout(_ aujourdhui: Jour) -> ErreurSurvol? {
        guard case .echec(let erreur) = modele.taches.chargement,
              case .echec = modele.agenda.chargement(du: aujourdhui),
              modele.notesRecentes == nil, modele.erreurNotes != nil
        else { return nil }
        return erreur
    }

    private func recharger() { Task { await modele.charger() } }

    @ViewBuilder
    private var bandeaux: some View {
        if modele.horsLigne || espaces.lectureSeule {
            VStack(spacing: 8) {
                if modele.horsLigne { BandeauHorsLigne() }
                if espaces.lectureSeule {
                    Label(espaces.moi?.message ?? "Ton compte est en lecture seule.", systemImage: "lock")
                        .font(.footnote)
                        .foregroundStyle(Jeton.texte2)
                }
            }
            .padding(.horizontal)
            .padding(.bottom, 8)
        }
    }

    // MARK: L'agenda

    @ViewBuilder
    private func cours(maintenant: Date) -> some View {
        let aujourdhui = Paris.jour(maintenant)
        switch modele.agenda.chargement(du: aujourdhui) {
        case .enCours:
            Section { Fantomes(nombre: 1) } header: { EnTete(titre: "Ensuite") }
        case .echec(let erreur):
            Section { LigneEchec(erreur: erreur, reessayer: recharger) } header: { EnTete(titre: "Ensuite") }
        case .pret:
            let evenements = modele.agenda.evenements(autourDe: aujourdhui, mois: 0...1)
            let point = Agenda.pointCours(parmi: evenements, maintenant: maintenant)
            if !point.enCours.isEmpty {
                Section {
                    ForEach(point.enCours) { cours in
                        carte(cours, reste: "encore \(Delai.texte(Agenda.minutes(de: maintenant, a: cours.end)))")
                    }
                } header: {
                    EnTete(titre: "En ce moment")
                }
            }
            Section {
                switch point.journee {
                case .aVenir: EmptyView()
                case .finie: LigneCalme("Rien d’autre à heure fixe aujourd’hui.")
                case .sansCours: LigneCalme("Rien à heure fixe aujourd’hui.")
                }
                if let suivant = point.suivant {
                    carte(suivant)
                } else if modele.agenda.chargement(du: aujourdhui.premierDuMois.decale(mois: 1)) == .enCours {
                    Fantomes(nombre: 1)
                } else {
                    LigneCalme("Rien d’autre de prévu dans ton agenda pour l’instant.")
                }
            } header: {
                EnTete(titre: "Ensuite", detail: point.suivant.map { Delai.avant($0, maintenant: maintenant) })
            }
        }
    }

    private func carte(_ cours: Evenement, reste: String? = nil) -> some View {
        CarteCours(evenement: cours, espaces: espaces, reste: reste) { evenement = cours }
            .matchedTransitionSource(id: cours.id, in: espaceDeNoms)
            .listRowBackground(Jeton.carte)
    }

    // MARK: Les tâches

    private func taches(_ aujourdhui: Jour) -> some View {
        let duJour = modele.duJour(aujourdhui)
        let montrees = toutesLesTaches ? duJour : Array(duJour.prefix(Self.tachesMontrees))
        return Section {
            switch modele.taches.chargement {
            case .premier:
                Fantomes(nombre: 3)
            case .echec(let erreur):
                LigneEchec(erreur: erreur, reessayer: recharger)
            case .pret:
                if duJour.isEmpty { LigneCalme("Rien à faire aujourd’hui.") }
                ForEach(montrees) { tache in ligne(tache, aujourdhui) }
                if montrees.count < duJour.count {
                    Button("Tout afficher (\(duJour.count))") { withAnimation { toutesLesTaches = true } }
                        .listRowBackground(Jeton.carte)
                }
            }
        } header: {
            EnTete(titre: "Aujourd’hui", detail: duJour.isEmpty ? nil : "\(duJour.count) tâche\(duJour.count > 1 ? "s" : "")")
        }
    }

    private func ligne(_ tache: Tache, _ aujourdhui: Jour) -> some View {
        NavigationLink(value: Destination.tache(tache.id)) {
            LigneTache(
                tache: tache,
                espace: nomDeLEspace(tache.space),
                aujourdhui: aujourdhui,
                cocher: espaces.lectureSeule ? nil : { modele.taches.basculer(tache.id) }
            )
        }
        .navigationLinkIndicatorVisibility(.hidden)
        .matchedTransitionSource(id: Destination.tache(tache.id).source, in: espaceDeNoms)
        .listRowInsets(EdgeInsets(top: 12, leading: 6, bottom: 12, trailing: 16))
        .listRowBackground(Jeton.carte)
    }

    // MARK: Les notes

    private func notes(_ aujourdhui: Jour) -> some View {
        Section {
            if let notes = modele.notesRecentes {
                if notes.isEmpty { LigneCalme("Aucune note pour l’instant.") }
                ForEach(notes) { note in
                    NavigationLink(value: Destination.note(note)) {
                        LigneNoteRecente(note: note, espace: nomDeLEspace(note.space), aujourdhui: aujourdhui)
                    }
                    .matchedTransitionSource(id: Destination.note(note).source, in: espaceDeNoms)
                    .listRowBackground(Jeton.carte)
                }
            } else if let erreur = modele.erreurNotes {
                LigneEchec(erreur: erreur, reessayer: recharger)
            } else {
                Fantomes(nombre: 2)
            }
        } header: {
            EnTete(titre: "Notes récentes")
        }
    }

    /// L'espace ne s'écrit que dans la vue d'ensemble.
    private func nomDeLEspace(_ slug: String) -> Espace? {
        espaces.slug == EspaceActif.ensemble ? espaces.espace(slug) : nil
    }
}

/// Les avis des tâches, de l'agenda, des notes et des fichiers, au même endroit.
struct AvisReunis: View {
    @Bindable var taches: ModeleTaches
    @Bindable var agenda: ModeleAgenda
    @Bindable var notes: ModeleNotes
    var fichiers: OuvreurFichiers?

    var body: some View {
        VStack(spacing: 0) {
            VueAvis(avis: $agenda.avis)
            VueAvis(avis: $taches.avis)
            VueAvis(avis: $notes.avis)
            if let fichiers { VueAvis(avis: Bindable(fichiers).avis) }
        }
        .animation(.default, value: taches.avis?.id)
        .animation(.default, value: agenda.avis?.id)
        .animation(.default, value: notes.avis?.id)
        .animation(.default, value: fichiers?.avis?.id)
        .sensoryFeedback(trigger: taches.avis?.id) { _, _ in taches.avis?.sorte == .echec ? .error : nil }
    }
}
