import SurvolKit
import SwiftUI

/// Fichiers : les espaces d'un côté, le contenu de l'espace choisi de l'autre. Une pile sur un écran étroit (on entre dans
/// un espace, puis dans ses dossiers), deux colonnes sur un iPhone Duo ouvert.
struct EcranFichiers: View {
    let session: Session
    let espaces: EspaceActif

    @State private var modele: ModeleFichiers
    @State private var choisi: String?
    /// L'espace où l'on est déjà ne se choisit pas une seconde fois ; ensuite, la personne mène.
    @State private var amorce = false
    @Namespace private var espaceDeNoms
    @Environment(\.teinte) private var teinte

    init(session: Session, espaces: EspaceActif) {
        self.session = session
        self.espaces = espaces
        _modele = State(initialValue: ModeleFichiers(session: session))
    }

    var body: some View {
        NavigationSplitView {
            listeDesEspaces
                .navigationTitle("Fichiers")
                .toolbar(removing: .sidebarToggle)
        } detail: {
            NavigationStack {
                if let choisi, espaces.espace(choisi) != nil {
                    dossier(Lieu(espace: choisi, dossier: nil))
                        .navigationDestination(for: Lieu.self) { dossier($0) }
                } else {
                    ContentUnavailableView("Choisis un espace", systemImage: "folder")
                        .background(Jeton.fond)
                }
            }
            // Un autre espace : on repart de sa racine.
            .id(choisi)
        }
        .navigationSplitViewStyle(.balanced)
        .onAppear { modele.ecouterLesEnvois() }
        .onChange(of: espaces.ouverts.map(\.slug), initial: true) { _, ouverts in
            guard !amorce, !ouverts.isEmpty else { return }
            amorce = true
            if ouverts.count == 1 { choisi = ouverts[0] } else if espaces.slug != EspaceActif.ensemble { choisi = espaces.slug }
        }
        .apercu($modele.apercu, depuis: espaceDeNoms, session: session, espaces: espaces) { modele.converti($0) }
        .sheet(item: $modele.presentation) { presentation in
            switch presentation {
            case .partage(let url):
                FeuillePartage(url: url).presentationDetents([.medium, .large])
            case .enregistrement(let url):
                EnregistrerDansFichiers(url: url) { modele.presentation = nil }
            }
        }
    }

    private func dossier(_ lieu: Lieu) -> some View {
        VueDossier(lieu: lieu, session: session, espaces: espaces, modele: modele, espaceDeNoms: espaceDeNoms)
    }

    private var listeDesEspaces: some View {
        List(selection: $choisi) {
            Section {
                ForEach(espaces.ouverts) { espace in
                    NavigationLink(value: espace.slug) {
                        HStack(spacing: 12) {
                            PointEspace(couleur: espace.color)
                            Text(espace.name)
                                .foregroundStyle(Jeton.texte)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .frame(minHeight: 44)
                    }
                    .listRowInsets(.vertical, 0)
                    .accessibilityElement(children: .combine)
                    .accessibilityHint("Ouvre les fichiers de cet espace")
                    .listRowBackground(choisi == espace.slug ? teinte.opacity(0.15) : Jeton.carte)
                }
            } header: {
                EnTete(titre: "Espaces")
            } footer: {
                if let stockage = modele.stockage { JaugeStockage(stockage: stockage).padding(.top, 12) }
            }
        }
        .accessibilityIdentifier("ecran-fichiers-espaces")
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(Jeton.fond)
        .overlay {
            if espaces.moi != nil, espaces.ouverts.isEmpty {
                ContentUnavailableView("Aucun espace", systemImage: "folder", description: Text("Tes espaces apparaîtront ici."))
            }
        }
        .task(id: session.reveils) { await modele.chargerStockage() }
    }
}
