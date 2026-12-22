import SwiftUI

/// Plus, le dernier onglet : le compte, l'espace actif, les écrans qui n'ont pas leur place dans la barre,
/// Réglages, Aide et « Se déconnecter ». Mêmes blocs que la page Plus du site, avec les composants du système.
struct EcranPlus<Ecran: View>: View {
    let session: Session
    let espaces: EspaceActif
    @Bindable var reglages: ModeleReglages
    let barre: Barre
    /// L'écran racine d'un onglet : Plus ouvre ainsi ceux de la barre qui n'y sont pas.
    @ViewBuilder let ecran: (Onglet) -> Ecran

    @State private var ouvert: Onglet?

    var body: some View {
        NavigationStack {
            List {
                Section { BoutonRecherche(session: session, espaces: espaces) }
                Section { compte }
                Section(entete: "Espace actif") { espaceActif }
                let autres = RaccourcisBarre.horsBarre(barre.onglets, coupes: espaces.moi?.modules_coupes ?? [])
                if !autres.isEmpty {
                    Section {
                        ForEach(autres) { onglet in
                            Button { ouvert = onglet } label: {
                                Label(onglet.titre, systemImage: onglet.symbole).foregroundStyle(Jeton.texte)
                            }
                        }
                    } header: {
                        EnTete(titre: "Écrans")
                    } footer: {
                        Text("Les raccourcis de la barre du bas se choisissent dans Réglages › Barre du bas.")
                    }
                }
                Section {
                    NavigationLink(value: DestinationReglages.reglages) {
                        Label("Réglages", systemImage: "gearshape").foregroundStyle(Jeton.texte)
                    }
                    LigneExterne(titre: "Aide", symbole: "info.circle", adresse: PagesDuSite.url("/aide", serveur: session.serveur))
                }
                Section { BoutonDeconnexion(session: session) }
            }
            .accessibilityIdentifier("ecran-plus")
            .listStyle(.insetGrouped)
            .scrollContentBackground(.hidden)
            .background(Jeton.fond)
            .navigationTitle("Plus")
            .navigationDestination(for: DestinationReglages.self) { destination($0) }
        }
        .overlay(alignment: .bottom) { VueAvis(avis: $reglages.avis) }
        .animation(.default, value: reglages.avis?.id)
        .sheet(item: $ouvert) { onglet in
            ecran(onglet).presentationDragIndicator(.visible)
        }
    }

    // MARK: Les blocs

    private var compte: some View {
        NavigationLink(value: DestinationReglages.compte) {
            HStack(spacing: 12) {
                PastilleCompte(nom: espaces.moi?.nom ?? "")
                VStack(alignment: .leading) {
                    Text("Compte").font(.headline).foregroundStyle(Jeton.texte)
                    if let moi = espaces.moi {
                        Text(moi.nom).font(.subheadline).foregroundStyle(Jeton.texte2)
                        Text(moi.email).font(.subheadline).foregroundStyle(Jeton.texte2)
                        if let ecole = moi.ecole {
                            Text(ecole).font(.subheadline).foregroundStyle(Jeton.texte2)
                        }
                    }
                }
            }
            .accessibilityElement(children: .combine)
        }
    }

    private var espaceActif: some View {
        NavigationLink(value: DestinationReglages.espaces) {
            HStack(spacing: 12) {
                if let choisi = espaces.choisi { PointEspace(couleur: choisi.color) }
                VStack(alignment: .leading) {
                    Text(espaces.choisi?.name ?? "Espaces").foregroundStyle(Jeton.texte)
                    Text("Changer d’espace").font(.subheadline).foregroundStyle(Jeton.texte2)
                }
            }
            .accessibilityElement(children: .combine)
        }
    }

    @ViewBuilder
    private func destination(_ vers: DestinationReglages) -> some View {
        switch vers {
        case .reglages: EcranReglages(session: session, espaces: espaces, modele: reglages)
        case .rappels: EcranRappels()
        case .compte: EcranCompte(session: session, espaces: espaces)
        case .espaces: EcranEspaces(session: session, espaces: espaces)
        case .barre: EcranBarre(espaces: espaces, modele: reglages)
        case .couleur(let slug): EcranCouleur(slug: slug, espaces: espaces, modele: reglages)
        case .licences: EcranLicences()
        case .suppression: EcranSuppression(session: session, modele: reglages)
        }
    }
}
