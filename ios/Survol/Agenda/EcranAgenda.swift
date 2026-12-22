import SurvolKit
import SwiftUI

/// L'agenda. Écran étroit : le Jour, et le Mois derrière lui (retour). iPhone Duo ouvert : les deux côte à côte.
struct EcranAgenda: View {
    let session: Session
    let espaces: EspaceActif

    @State private var modele: ModeleAgenda
    @State private var notes: ModeleNotes
    /// La note prise sur un cours s'ouvre ici : on revient au même jour.
    @State private var chemin: [Destination] = []
    @State private var colonne = NavigationSplitViewColumn.detail
    @State private var feuille: Feuille?
    /// L'heure touchée dans la grille : elle reste marquée jusqu'à ce que la feuille y soit rentrée.
    @State private var ebauche: Heure?
    /// Sa fiche se ferme d'abord : le clavier de la page ne s'ouvre pas sous une feuille.
    @State private var aNoter: Evenement?
    @Namespace private var espaceDeNoms
    @Environment(\.horizontalSizeClass) private var largeur
    @Environment(\.teinte) private var teinte

    enum Feuille: Identifiable {
        /// L'heure touchée dans la grille ; absente avec « + ».
        case nouveau(Heure?), detail(Evenement)

        var id: String {
            switch self {
            case .nouveau(let debut): debut.map { "nouveau-\($0)" } ?? "nouveau"
            case .detail(let evenement): evenement.id
            }
        }
    }

    init(session: Session, espaces: EspaceActif) {
        self.session = session
        self.espaces = espaces
        _modele = State(initialValue: ModeleAgenda(session: session, espaces: espaces))
        _notes = State(initialValue: ModeleNotes(session: session, espaces: espaces))
    }

    var body: some View {
        NavigationSplitView(preferredCompactColumn: $colonne) {
            VStack(spacing: 0) {
                VueMois(modele: modele, espaces: espaces) { jour in
                    modele.allerA(jour)
                    colonne = .detail
                }
                if largeur == .compact { rangeeDuBas }
            }
            // L'année seulement si ce n'est pas celle-ci, comme dans Notes : le titre partage sa ligne avec la pastille.
            .navigationTitle(modele.mois.nomDuMois.capitalized + (modele.mois.annee == Paris.jour(Date()).annee ? "" : " \(modele.mois.annee)"))
            // À gauche, sur la ligne de la pastille : la grille garde sa hauteur.
            .toolbarTitleDisplayMode(.inlineLarge)
            .choixEspace(espaces)
            .toolbar(removing: .sidebarToggle)
        } detail: {
            NavigationStack(path: $chemin) {
                VStack(spacing: 0) {
                    VueJour(
                        modele: modele, espaces: espaces, espaceDeNoms: espaceDeNoms, ebauche: ebauche,
                        creer: espaces.lectureSeule ? nil : { creer(a: $0) }
                    ) { feuille = .detail($0) }
                    rangeeDuBas.overlay(alignment: .top) { fondu }
                }
                .navigationTitle(modele.jour.jourEtMois)
                .navigationSubtitle("\(modele.jour.nomDuJour) · semaine \(modele.jour.semaine)")
                .navigationBarTitleDisplayMode(.inline)
                .choixEspace(espaces)
                .navigationDestination(for: Destination.self) { destination in
                    NoteOuverte(resume: destination.note, modele: notes, espaces: espaces, reveils: session.reveils)
                }
            }
        }
        .navigationSplitViewStyle(.balanced)
        .overlay(alignment: .bottom) {
            VStack(spacing: 0) {
                VueAvis(avis: $modele.avis)
                VueAvis(avis: $notes.avis)
            }
        }
        .sheet(item: $feuille, onDismiss: feuilleFermee) { feuille in
            contenu(de: feuille).navigationTransition(.zoom(sourceID: feuille.id, in: espaceDeNoms))
        }
        .onAppear { modele.montrerLaCopie(modele.mois) }
        .surRetouche { modele.glisserVers(Paris.jour(Date())) }
        .task(id: Demande(mois: modele.mois, reveils: session.reveils)) {
            let mois = modele.mois
            await modele.charger(mois)
            // Les mois voisins se lisent ainsi hors connexion, et s'ouvrent sans attendre.
            for voisin in [1, -1] where !Task.isCancelled { await modele.charger(mois.decale(mois: voisin)) }
        }
        // Un événement enregistré à un autre jour change aussi le jour : un seul retour, celui de la réussite.
        .sensoryFeedback(trigger: modele.jour) { _, _ in feuille == nil ? .selection : nil }
        .sensoryFeedback(.success, trigger: modele.enregistres)
        .onChange(of: Demandes.partagees.destination, initial: true) { _, destination in
            guard case .agenda(let jour) = destination else { return }
            Demandes.partagees.destination = nil
            modele.allerA(jour)
            chemin = []
            colonne = .detail
        }
    }

    private func creer(a debut: Heure) {
        ebauche = debut
        feuille = .nouveau(debut)
    }

    private func feuilleFermee() {
        ebauche = nil
        guard let evenement = aNoter else { return }
        aNoter = nil
        guard chemin.isEmpty, let destination = notes.prendreUneNote(sur: evenement) else { return }
        chemin.append(destination)
    }

    private struct Demande: Equatable {
        let mois: Jour
        let reveils: Int
    }

    @ViewBuilder
    private func contenu(de feuille: Feuille) -> some View {
        switch feuille {
        case .nouveau(let debut):
            NavigationStack {
                FormulaireEvenement(modele: modele, espaces: espaces, evenement: nil, debut: debut) { self.feuille = nil }
                    .toolbar {
                        ToolbarItem(placement: .cancellationAction) {
                            Button(role: .close) { self.feuille = nil }.tint(Jeton.texte)
                        }
                    }
            }
        case .detail(let evenement):
            FicheEvenement(
                modele: modele, espaces: espaces, evenement: evenement,
                noter: espaces.lectureSeule ? nil : { aNoter = evenement; self.feuille = nil }
            ) { self.feuille = nil }
        }
    }

    /// Sous la journée, jamais dessus : aucun horaire ne passe derrière.
    private var rangeeDuBas: some View {
        GlassEffectContainer {
            HStack {
                Button("Aujourd’hui") {
                    modele.glisserVers(Paris.jour(Date()))
                }
                .font(.body.weight(.semibold))
                .buttonStyle(.glass)
                .controlSize(.large)
                .tint(teinte)
                Spacer()
                if !espaces.lectureSeule {
                    BoutonPlus(titre: "Nouvel événement") { feuille = .nouveau(nil) }
                        .matchedTransitionSource(id: "nouveau", in: espaceDeNoms)
                }
            }
        }
        .padding(.horizontal)
        .padding(.top, 8)
        .padding(.bottom, sansAvis ? 12 : 76)
        .animation(.snappy, value: sansAvis)
        .background(Jeton.fond)
    }

    private var sansAvis: Bool { modele.avis == nil && notes.avis == nil }

    private var fondu: some View {
        LinearGradient(colors: [Jeton.fond.opacity(0), Jeton.fond], startPoint: .top, endPoint: .bottom)
            .frame(height: 24)
            .offset(y: -24)
            .allowsHitTesting(false)
    }
}
