import SurvolKit
import SwiftUI

/// Réglages : ce qui sert sur le téléphone et que l'API sait faire. Le reste (membres, modules, agenda, jetons…) se
/// règle sur le site.
struct EcranReglages: View {
    let session: Session
    let espaces: EspaceActif
    @Bindable var modele: ModeleReglages

    var body: some View {
        List {
            if let note {
                Section {
                    Label(note.texte, systemImage: note.symbole)
                        .font(.footnote)
                        .foregroundStyle(Jeton.texte2)
                }
            }
            apparence
            Section(entete: "Espaces") {
                NavigationLink(value: DestinationReglages.espaces) {
                    VStack(alignment: .leading) {
                        Text("Espaces").foregroundStyle(Jeton.texte)
                        Text(espaces.choisi.map { "Actif : \($0.name)" } ?? "Choisir, couleur")
                            .font(.subheadline)
                            .foregroundStyle(Jeton.texte2)
                    }
                    .accessibilityElement(children: .combine)
                }
            }
            Section {
                NavigationLink(value: DestinationReglages.rappels) {
                    Label("Rappels", systemImage: "bell").foregroundStyle(Jeton.texte)
                }
            }
            Section {
                LigneExterne(
                    titre: "Appareils connectés",
                    symbole: "iphone",
                    adresse: PagesDuSite.url("/settings/compte#appareils", serveur: session.serveur)
                )
            } footer: {
                Text("Voir les appareils où ton compte est ouvert, et en déconnecter un, sur le site.")
            }
            Section {
                NavigationLink(value: DestinationReglages.compte) {
                    Label("Compte et confidentialité", systemImage: "hand.raised").foregroundStyle(Jeton.texte)
                }
            }
        }
        .accessibilityIdentifier("ecran-reglages")
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(Jeton.fond)
        .navigationTitle("Réglages")
        .navigationBarTitleDisplayMode(.large)
        .refreshable { await modele.charger() }
    }

    /// Hors connexion ou en lecture seule : les réglages se lisent, ils ne se changent pas.
    private var note: (texte: String, symbole: String)? {
        if espaces.lectureSeule {
            return (espaces.moi?.message ?? "Ton compte est en lecture seule : les réglages ne changent plus.", "lock")
        }
        if modele.horsLigne { return ("Hors connexion : les réglages se modifient en ligne.", "wifi.slash") }
        return nil
    }

    @ViewBuilder
    private var apparence: some View {
        if modele.reglages != nil {
            Section {
                Picker("Thème", selection: $modele.apparence) {
                    ForEach(Apparence.allCases) { Text($0.titre).tag($0) }
                }
                .pickerStyle(.menu)
                .disabled(!modele.peutEcrire)
                NavigationLink(value: DestinationReglages.barre) {
                    VStack(alignment: .leading) {
                        Text("Barre du bas").foregroundStyle(Jeton.texte)
                        Text(resumeDeLaBarre).font(.subheadline).foregroundStyle(Jeton.texte2)
                    }
                    .accessibilityElement(children: .combine)
                }
            } header: {
                EnTete(titre: "Apparence")
            } footer: {
                Text("Par défaut, Survol suit le réglage clair ou sombre de ton iPhone.")
            }
        } else if let echec = modele.echec {
            Section {
                Text(echec.phrase).foregroundStyle(Jeton.texte)
                Button("Réessayer") { Task { await modele.charger() } }
            }
        }
    }

    /// « Accueil, Notes, Agenda » : les onglets de la barre, sans « Plus » qui y est toujours.
    private var resumeDeLaBarre: String {
        Barre(cles: modele.clesDeLaBarre).onglets.dropLast().map(\.titre).joined(separator: ", ")
    }
}
