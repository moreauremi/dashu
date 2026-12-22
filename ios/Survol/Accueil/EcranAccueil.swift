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
    @State private var chemin: [Destination] = []
    @State private var aSupprimer: Tache?
    @State private var toutesLesTaches = false
    /// L'événement dont la note se crée.
    @State private var noteEnCours: String?
    @Namespace private var espaceDeNoms

    /// Au-delà, les tâches en retard cacheraient les notes.
    private static let tachesMontrees = 5
    /// À partir de cette heure, demain compte autant qu'aujourd'hui.
    private static let soir = 18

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
        NavigationStack(path: $chemin) {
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
                espaceDeNoms: espaceDeNoms,
                noter: espaces.lectureSeule ? nil : { noter($0) }
            ))
        }
        .overlay(alignment: .bottom) { AvisReunis(taches: modele.taches, agenda: modele.agenda, notes: notesOuvertes) }
        .confirmerSuppression($aSupprimer) { modele.taches.supprimer($0.id) }
        .onAppear { modele.montrerLaCopie() }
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
        let point = Agenda.pointCours(parmi: modele.agenda.evenements(autourDe: aujourdhui, mois: 0...1), maintenant: maintenant)
        let agendaLu = montre("calendar") && modele.agenda.chargement(du: aujourdhui) == .pret
        let tachesLues = montre("tasks") && modele.taches.chargement == .pret
        let phrase = Agenda.phraseDuMoment(agendaLu ? point : nil, taches: tachesLues ? modele.duJour(aujourdhui).count : nil, jour: aujourdhui)
        return List {
            if echec == nil {
                if let phrase { Section { PhraseDuMoment(texte: phrase) } }
                if montre("calendar") { cours(point, maintenant: maintenant) }
                if montre("tasks") { taches(aujourdhui, soir: point.journee == .finie || Horodatage(date: maintenant).heure.heure >= Self.soir) }
                if montre("notes") { notes(aujourdhui) }
            }
        }
        // Un cours qui commence ou finit : les cartes changent de place, sans saut.
        .animation(.default, value: point.enCours.map(\.id) + [point.suivant?.id ?? "", phrase ?? ""])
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
                    Button("Réessayer") { recharger() }.buttonStyle(.plein)
                }
            }
        }
        .safeAreaBar(edge: .top) { lectureSeule }
        .bandeauHorsLigne(modele.horsLigne)
        .bandeauAnnonces(session)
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
    private var lectureSeule: some View {
        if espaces.lectureSeule {
            Label(espaces.moi?.message ?? "Ton compte est en lecture seule.", systemImage: "lock")
                .font(.footnote)
                .foregroundStyle(Jeton.texte2)
                .padding(.horizontal)
                .padding(.bottom, 8)
        }
    }

    // MARK: L'agenda

    @ViewBuilder
    private func cours(_ point: Agenda.PointCours, maintenant: Date) -> some View {
        let aujourdhui = Paris.jour(maintenant)
        switch modele.agenda.chargement(du: aujourdhui) {
        case .enCours:
            Section { Fantomes(nombre: 1) } header: { EnTete(titre: "Ensuite") }
        case .echec(let erreur):
            Section { LigneEchec(erreur: erreur, reessayer: recharger) } header: { EnTete(titre: "Ensuite") }
        case .pret:
            if !point.enCours.isEmpty {
                Section {
                    ForEach(point.enCours) { cours in
                        carte(cours, aujourdhui: aujourdhui, reste: "encore \(Delai.texte(Agenda.minutes(de: maintenant, a: cours.end)))")
                    }
                } header: {
                    EnTete(titre: "En ce moment")
                }
            }
            if !point.touteLaJournee.isEmpty {
                Section { ForEach(point.touteLaJournee) { carte($0, aujourdhui: aujourdhui) } } header: { EnTete(titre: "Toute la journée") }
            }
            if let suivant = point.suivant {
                let delai = Delai.avant(suivant, maintenant: maintenant)
                Section { carte(suivant, aujourdhui: aujourdhui) } header: { EnTete(titre: "Ensuite", detail: delai).quiCompte(delai) }
            } else if modele.agenda.chargement(du: aujourdhui.premierDuMois.decale(mois: 1)) == .enCours {
                Section { Fantomes(nombre: 1) } header: { EnTete(titre: "Ensuite") }
            }
        }
    }

    private func carte(_ cours: Evenement, aujourdhui: Jour, reste: String? = nil) -> some View {
        CarteCours(
            evenement: cours, espaces: espaces, reste: reste, noteEnCours: noteEnCours == cours.id,
            noter: espaces.lectureSeule || !cours.couvre(aujourdhui) ? nil : { noter(cours) }
        ) { evenement = cours }
            .contextMenu {
                Button("Ouvrir", systemImage: "eye") { evenement = cours }
                if !espaces.lectureSeule {
                    Button("Prendre une note", systemImage: "square.and.pencil") { noter(cours) }
                }
            } preview: {
                ApercuEvenement(evenement: cours, espaces: espaces)
            }
            .matchedTransitionSource(id: cours.id, in: espaceDeNoms)
            .listRowBackground(Jeton.carte)
    }

    private func noter(_ cours: Evenement) {
        guard noteEnCours == nil else { return }
        noteEnCours = cours.id
        Task {
            let note = await notesOuvertes.prendreUneNote(sur: cours)
            noteEnCours = nil
            // Autre chose s'est ouvert entre-temps : on ne pousse rien par-dessus.
            if let note, chemin.isEmpty { chemin.append(.note(note)) }
        }
    }

    // MARK: Les tâches

    /// Celles d'aujourd'hui. Le soir, ou s'il n'y en a pas, celles du prochain jour où quelque chose est à rendre.
    @ViewBuilder
    private func taches(_ aujourdhui: Jour, soir: Bool) -> some View {
        let duJour = modele.duJour(aujourdhui)
        if modele.taches.chargement != .pret || !duJour.isEmpty { dAujourdhui(duJour, aujourdhui) }
        if soir || duJour.isEmpty, modele.taches.chargement == .pret, let ensuite = modele.pourEnsuite(aujourdhui) {
            Section {
                ForEach(ensuite.taches.prefix(Self.tachesMontrees)) { tache in ligne(tache, aujourdhui) }
            } header: {
                EnTete(titre: "Pour \(ensuite.jour.relatif(a: aujourdhui))", detail: Self.nombre(ensuite.taches.count)).quiCompte(ensuite.taches.count)
            }
        }
    }

    private static func nombre(_ taches: Int) -> String { "\(taches) tâche\(taches > 1 ? "s" : "")" }

    private func dAujourdhui(_ duJour: [Tache], _ aujourdhui: Jour) -> some View {
        let montrees = toutesLesTaches ? duJour : Array(duJour.prefix(Self.tachesMontrees))
        let enRetard = duJour.count { tache in tache.due_date.map { $0 < aujourdhui } ?? false }
        let detail = Self.nombre(duJour.count) + (enRetard > 0 ? ", \(enRetard) en retard" : "")
        return Section {
            switch modele.taches.chargement {
            case .premier:
                Fantomes(nombre: 3)
            case .echec(let erreur):
                LigneEchec(erreur: erreur, reessayer: recharger)
            case .pret:
                ForEach(montrees) { tache in ligne(tache, aujourdhui) }
                if montrees.count < duJour.count {
                    Button("Tout afficher (\(duJour.count))") { withAnimation { toutesLesTaches = true } }
                        .listRowBackground(Jeton.carte)
                }
            }
        } header: {
            EnTete(titre: "Aujourd’hui", detail: duJour.isEmpty ? nil : detail).quiCompte(detail)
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
        .contextMenu {
            menu(tache)
        } preview: {
            ApercuTache(tache: tache, espace: nomDeLEspace(tache.space), aujourdhui: aujourdhui)
        }
        .accessibilityActions { menu(tache) }
        .matchedTransitionSource(id: Destination.tache(tache.id).source, in: espaceDeNoms)
        .listRowInsets(EdgeInsets(top: 12, leading: 6, bottom: 12, trailing: 16))
        .listRowBackground(Jeton.carte)
    }

    private func menu(_ tache: Tache) -> some View {
        MenuTache(tache: tache, modele: modele.taches, lectureSeule: espaces.lectureSeule) {
            chemin.append(.tache(tache.id))
        } supprimer: {
            aSupprimer = tache
        }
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
                    .contextMenu {
                        menu(note)
                    } preview: {
                        ApercuNote(note: note, client: session.client)
                    }
                    .accessibilityActions { menu(note) }
                    .matchedTransitionSource(id: Destination.note(note).source, in: espaceDeNoms)
                    .listRowBackground(Jeton.carte)
                }
            } else if let erreur = modele.erreurNotes {
                LigneEchec(erreur: erreur, reessayer: recharger)
            } else {
                Fantomes(nombre: 4)
            }
        } header: {
            EnTete(titre: "Notes récentes")
        }
    }

    private func menu(_ note: ResumeNote) -> some View {
        MenuNote(note: note, modele: notesOuvertes) { chemin.append(.note(note)) }
    }

    /// L'espace ne s'écrit que dans la vue d'ensemble.
    private func nomDeLEspace(_ slug: String) -> Espace? {
        espaces.slug == EspaceActif.ensemble ? espaces.espace(slug) : nil
    }
}

extension View {
    /// Un nombre qui baisse roule vers le suivant, au lieu d'être remplacé.
    func quiCompte(_ valeur: some Equatable) -> some View {
        contentTransition(.numericText(countsDown: true)).animation(.smooth, value: valeur)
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
    }
}
