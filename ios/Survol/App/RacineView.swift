import SwiftUI

/// La barre d'onglets du système (verre, réduction au défilement, « Plus » à
/// part). Chaque écran vit dans son dossier ; en attendant eux, `ecran(_:)`
/// rend un écran provisoire. Pour brancher un écran : remplacer la ligne de son
/// onglet dans `ecran(_:)` par sa vue racine. Les onglets suivent `mobile_tabs`
/// (Plus › Réglages › Barre du bas) ; la sélection change avec la liste (`Barre`).
struct RacineView: View {
    let session: Session
    @State private var barre: Barre
    @State private var espaces: EspaceActif
    @State private var reglages: ModeleReglages
    @State private var messages: ModeleMessages
    @State private var retouches: [Onglet: Int] = [:]

    init(session: Session) {
        self.session = session
        let espaces = EspaceActif(session: session)
        _espaces = State(initialValue: espaces)
        let reglages = ModeleReglages(session: session, espaces: espaces)
        _reglages = State(initialValue: reglages)
        _barre = State(initialValue: Barre(cles: ModeEssai.barre ?? reglages.clesDeLaBarre))
        _messages = State(initialValue: ModeleMessages(session: session, espaces: espaces))
    }

    var body: some View {
        TabView(selection: choix) {
            // Une place garde son identité, on y change l'onglet : sur l'iPhone Duo replié, la barre verticale d'iOS 27.3
            // mélange les icônes quand un onglet se déplace. « Plus », où ce réglage s'ouvre, garde la sienne.
            ForEach(places, id: \.id) { place in
                let onglet = place.onglet
                Tab(onglet.titre, systemImage: onglet.symbole, value: onglet) {
                    contenu(de: onglet)
                        .environment(\.retouches, retouches[onglet] ?? 0)
                }
                .badge(nonLus(onglet))
            }
        }
        // L'agenda garde sa rangée « Aujourd'hui, + » : la barre n'y bouge pas (DESIGN.md § 2.1). Dans Plus non plus : une page
        // courte ne défile pas, et rien n'y ferait revenir la barre réduite.
        .tabBarMinimizeBehavior([.agenda, .plus].contains(barre.selection) ? .never : .onScrollDown)
        .preferredColorScheme(reglages.apparence.schema)
        .messagesEnDirect(messages)
        // Une seule fois : la pastille de l'espace existe dans chaque onglet.
        .sensoryFeedback(.selection, trigger: espaces.slug)
        .actionsDuSysteme(session: session, espaces: espaces, barre: $barre)
        .task(id: session.reveils) {
            async let lesEspaces: Void = espaces.charger()
            async let lesReglages: Void = reglages.charger()
            _ = await (lesEspaces, lesReglages)
            if let moi = espaces.moi { session.envois.ouvrir(compte: moi.id) }
            session.envois.reprendreTout()
            await reglages.chargerLaPhoto()
            await ModeleRevisions.envoyerCeQuiAttend(session, espaces)
            await ModeleTaches.envoyerLesAjouts(session, espaces)
            await ModeleNotes.envoyerLesNouvelles(session, espaces)
        }
        // Sans attendre le réseau : la copie de l'iPhone dit déjà quel compte c'est.
        .onChange(of: espaces.moi?.id, initial: true) { _, compte in if let compte { session.envois.ouvrir(compte: compte) } }
        // Pas en mode essai : la question d'iOS couvrirait les captures.
        .task { if !ModeEssai.actif { await Autorisation.demanderAuDebut() } }
        // Un réglage changé ici ou ailleurs, un module coupé : la liste et la sélection changent d'un seul geste.
        .onChange(of: reglages.clesDeLaBarre) { _, cles in barre.remplacer(cles: ModeEssai.barre ?? cles) }
        // En dernier : les feuilles posées au-dessus en héritent aussi.
        .teinteDeLEspace(espaces.choisi?.color)
    }

    private var places: [(id: Int, onglet: Onglet)] {
        barre.onglets.enumerated().map { ($1 == .plus ? -1 : $0, $1) }
    }

    /// Le système redit l'onglet déjà choisi quand on le retouche.
    private var choix: Binding<Onglet> {
        Binding(
            get: { barre.selection },
            set: { onglet in
                guard onglet == barre.selection else { return barre.selection = onglet }
                retouches[onglet, default: 0] += 1
                // L'agenda n'a pas de haut : il revient à aujourd'hui (`surRetouche`).
                if onglet != .agenda { Remontee.faire() }
            }
        )
    }

    @ViewBuilder
    private func contenu(de onglet: Onglet) -> some View {
        switch onglet {
        case .plus:
            EcranPlus(session: session, espaces: espaces, reglages: reglages, barre: barre, messagesNonLus: messages.nonLus) { ecran($0) }
        default:
            ecran(onglet)
        }
    }

    /// La pastille des messages, sur leur onglet, ou sur Plus quand ils n'y ont pas leur place.
    private func nonLus(_ onglet: Onglet) -> Int {
        onglet == (barre.onglets.contains(.messages) ? .messages : .plus) ? messages.nonLus : 0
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
        case .messages:
            EcranMessages(modele: messages)
        case .revisions:
            EcranRevisions(session: session, espaces: espaces)
        case .minuteur:
            EcranMinuteur(session: session, espaces: espaces)
        case .tableaux:
            EcranTableaux(session: session, espaces: espaces)
        case .plus:
            EcranProvisoire(titre: onglet.titre, symbole: onglet.symbole)
        }
    }
}

#Preview {
    RacineView(session: .ouvrir())
}
