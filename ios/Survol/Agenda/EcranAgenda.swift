import SurvolKit
import SwiftUI

/// L'agenda. Écran étroit : le Jour, et le Mois derrière lui (retour). iPhone Duo ouvert : les deux côte à côte.
struct EcranAgenda: View {
    let session: Session
    let espaces: EspaceActif

    @State private var modele: ModeleAgenda
    @State private var colonne = NavigationSplitViewColumn.detail
    @State private var feuille: Feuille?
    @Namespace private var espaceDeNoms
    @Environment(\.horizontalSizeClass) private var largeur

    enum Feuille: Identifiable {
        case nouveau, detail(Evenement)

        var id: String {
            switch self {
            case .nouveau: "nouveau"
            case .detail(let evenement): evenement.id
            }
        }
    }

    init(session: Session, espaces: EspaceActif) {
        self.session = session
        self.espaces = espaces
        _modele = State(initialValue: ModeleAgenda(session: session, espaces: espaces))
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
            .navigationTitle("\(modele.mois.nomDuMois.capitalized) \(String(modele.mois.annee))")
            .navigationBarTitleDisplayMode(.inline)
            .choixEspace(espaces)
            .toolbar(removing: .sidebarToggle)
        } detail: {
            VStack(spacing: 0) {
                VueJour(modele: modele, espaces: espaces, espaceDeNoms: espaceDeNoms) { feuille = .detail($0) }
                rangeeDuBas.overlay(alignment: .top) { fondu }
            }
                .navigationTitle(modele.jour.jourEtMois)
                .navigationSubtitle("\(modele.jour.nomDuJour) · semaine \(modele.jour.semaine)")
                .navigationBarTitleDisplayMode(.inline)
                .choixEspace(espaces)
        }
        .navigationSplitViewStyle(.balanced)
        .overlay(alignment: .bottom) { VueAvis(avis: $modele.avis) }
        .animation(.default, value: modele.avis?.id)
        .sheet(item: $feuille) { feuille in
            contenu(de: feuille).navigationTransition(.zoom(sourceID: feuille.id, in: espaceDeNoms))
        }
        .task(id: Demande(mois: modele.mois, reveils: session.reveils)) {
            await modele.charger(modele.mois)
            // Le mois suivant se lit ainsi hors connexion, et s'ouvre sans attendre.
            if !Task.isCancelled { await modele.charger(modele.mois.decale(mois: 1)) }
        }
        .sensoryFeedback(.selection, trigger: modele.jour)
        .onChange(of: Demandes.partagees.destination, initial: true) { _, destination in
            guard case .agenda(let jour) = destination else { return }
            Demandes.partagees.destination = nil
            modele.allerA(jour)
            colonne = .detail
        }
    }

    private struct Demande: Equatable {
        let mois: Jour
        let reveils: Int
    }

    @ViewBuilder
    private func contenu(de feuille: Feuille) -> some View {
        switch feuille {
        case .nouveau:
            NavigationStack {
                FormulaireEvenement(modele: modele, espaces: espaces, evenement: nil) { self.feuille = nil }
                    .toolbar {
                        ToolbarItem(placement: .cancellationAction) {
                            Button(role: .close) { self.feuille = nil }.tint(Jeton.texte)
                        }
                    }
            }
        case .detail(let evenement):
            FicheEvenement(modele: modele, espaces: espaces, evenement: evenement) { self.feuille = nil }
        }
    }

    /// Sous la journée, jamais dessus : aucun horaire ne passe derrière.
    private var rangeeDuBas: some View {
        GlassEffectContainer {
            HStack {
                Button("Aujourd’hui") {
                    modele.allerA(Paris.jour(Date()))
                }
                .font(.body.weight(.semibold))
                .buttonStyle(.glass)
                .controlSize(.large)
                .tint(.accentColor)
                Spacer()
                if !espaces.lectureSeule {
                    BoutonPlus(titre: "Nouvel événement") { feuille = .nouveau }
                        .matchedTransitionSource(id: "nouveau", in: espaceDeNoms)
                }
            }
        }
        .padding(.horizontal)
        .padding(.top, 8)
        .padding(.bottom, modele.avis == nil ? 12 : 76)
        .background(Jeton.fond)
    }

    private var fondu: some View {
        LinearGradient(colors: [Jeton.fond.opacity(0), Jeton.fond], startPoint: .top, endPoint: .bottom)
            .frame(height: 24)
            .offset(y: -24)
            .allowsHitTesting(false)
    }
}
