import SwiftUI

/// La barre d'onglets du système (verre, réduction au défilement, « Plus » à
/// part). Chaque écran vit dans son dossier ; en attendant eux, `ecran(_:)`
/// rend un écran provisoire. Pour brancher un écran : remplacer la ligne de son
/// onglet dans `ecran(_:)` par sa vue racine. Les onglets suivent `mobile_tabs`
/// (Plus › Réglages › Barre du bas) ; la sélection change avec la liste (`Barre`).
struct RacineView: View {
    let session: Session
    @State private var barre = Barre(cles: ModeEssai.barre ?? Barre.parDefaut)
    @State private var espaces: EspaceActif
    @State private var reglages: ModeleReglages

    init(session: Session) {
        self.session = session
        let espaces = EspaceActif(session: session)
        _espaces = State(initialValue: espaces)
        _reglages = State(initialValue: ModeleReglages(session: session, espaces: espaces))
    }

    var body: some View {
        TabView(selection: $barre.selection) {
            // Une place garde son identité, on y change l'onglet : sur l'iPhone Duo replié, la barre verticale d'iOS 27.3
            // mélange les icônes quand un onglet se déplace. « Plus », où ce réglage s'ouvre, garde la sienne.
            ForEach(places, id: \.id) { place in
                let onglet = place.onglet
                Tab(onglet.titre, systemImage: onglet.symbole, value: onglet) {
                    contenu(de: onglet)
                }
            }
        }
        // L'agenda garde sa rangée « Aujourd'hui, + » : la barre n'y bouge pas (DESIGN.md § 2.1).
        .tabBarMinimizeBehavior(barre.selection == .agenda ? .never : .onScrollDown)
        .preferredColorScheme(reglages.apparence.schema)
        .actionsDuSysteme(session: session, espaces: espaces, barre: $barre)
        .task(id: session.reveils) {
            async let lesEspaces: Void = espaces.charger()
            async let lesReglages: Void = reglages.charger()
            _ = await (lesEspaces, lesReglages)
            await reglages.chargerLaPhoto()
        }
        // Pas en mode essai : la question d'iOS couvrirait les captures.
        .task { if !ModeEssai.actif { await Autorisation.demanderAuDebut() } }
        // Un réglage changé ici ou ailleurs, un module coupé : la liste et la sélection changent d'un seul geste.
        .onChange(of: reglages.clesDeLaBarre) { _, cles in barre.remplacer(cles: ModeEssai.barre ?? cles) }
    }

    private var places: [(id: Int, onglet: Onglet)] {
        barre.onglets.enumerated().map { ($1 == .plus ? -1 : $0, $1) }
    }

    @ViewBuilder
    private func contenu(de onglet: Onglet) -> some View {
        switch onglet {
        case .plus:
            EcranPlus(session: session, espaces: espaces, reglages: reglages, barre: barre) { ecran($0) }
        default:
            ecran(onglet)
        }
    }

    /// L'écran racine d'un onglet. Plus l'ouvre aussi pour ceux qui n'ont pas leur place dans la barre.
    @ViewBuilder
    private func ecran(_ onglet: Onglet) -> some View {
        switch onglet {
        case .taches:
            EcranTaches(session: session, espaces: espaces)
        case .agenda:
            EcranAgenda(session: session, espaces: espaces)
        case .notes:
            EcranNotes(session: session, espaces: espaces)
        case .accueil:
            EcranAccueil(session: session, espaces: espaces)
        case .fichiers:
            EcranFichiers(session: session, espaces: espaces)
        case .plus:
            EcranProvisoire(titre: onglet.titre, symbole: onglet.symbole)
        }
    }
}

#Preview {
    RacineView(session: .ouvrir())
}
