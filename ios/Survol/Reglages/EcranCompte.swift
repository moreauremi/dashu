import SwiftUI

/// Compte : qui est connecté, les textes que l'App Store demande (confidentialité, conditions,
/// licences), le support, l'export des données et la suppression du compte.
struct EcranCompte: View {
    let session: Session
    let espaces: EspaceActif
    let reglages: ModeleReglages

    /// « 0.1.0 (14) » : la version et le numéro de construction de l'app.
    static var version: String {
        let infos = Bundle.main.infoDictionary
        let numero = infos?["CFBundleShortVersionString"] as? String ?? "?"
        let construction = infos?["CFBundleVersion"] as? String ?? "?"
        return "\(numero) (\(construction))"
    }

    private static let support = URL(string: "mailto:support@survol.dev")!

    var body: some View {
        List {
            Section { identite }
            SectionsCompte(session: session, espaces: espaces, reglages: reglages) { jpeg in
                reglages.photoChangee(jpeg)
            }
            if espaces.lectureSeule {
                Section {
                    Label(espaces.moi?.message ?? "Ton compte est en lecture seule.", systemImage: "lock")
                        .font(.footnote)
                        .foregroundStyle(Jeton.texte2)
                }
            }
            Section {
                LigneExterne(
                    titre: "Exporter mes données",
                    symbole: "square.and.arrow.down",
                    adresse: PagesDuSite.url("/settings/donnees", serveur: session.serveur)
                )
            } header: {
                EnTete(titre: "Tes données")
            } footer: {
                Text("L’archive se télécharge depuis Safari, sur le site de Survol.").foregroundStyle(Jeton.texte2)
            }
            Section {
                NavigationLink(value: DestinationReglages.suppression) {
                    Label("Supprimer mon compte", systemImage: "trash").foregroundStyle(Jeton.danger)
                }
            }
            Section(entete: "Confidentialité") {
                LigneExterne(titre: "Politique de confidentialité", adresse: PagesDuSite.url("/confidentialite", serveur: session.serveur))
                LigneExterne(titre: "Conditions d’utilisation", adresse: PagesDuSite.url("/cgu", serveur: session.serveur))
                LigneExterne(titre: "Mentions légales", adresse: PagesDuSite.url("/mentions-legales", serveur: session.serveur))
                NavigationLink("Licences des composants", value: DestinationReglages.licences)
            }
            Section(entete: "À propos") {
                LabeledContent("Version") { Text(Self.version).foregroundStyle(Jeton.texte2) }
                LigneExterne(titre: "Contacter le support", detail: "support@survol.dev", adresse: Self.support, ouvre: "Mail")
            }
        }
        .accessibilityIdentifier("ecran-compte")
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(Jeton.fond)
        .navigationTitle("Compte")
        .navigationBarTitleDisplayMode(.inline)
        .hautDePage()
    }

    private var identite: some View {
        HStack(spacing: 12) {
            PastilleCompte(nom: espaces.moi?.nom ?? "", photo: reglages.photo)
            VStack(alignment: .leading) {
                if let moi = espaces.moi {
                    Text(moi.nom).font(.headline).foregroundStyle(Jeton.texte)
                    Text(moi.email).font(.subheadline).foregroundStyle(Jeton.texte2)
                    if let ecole = moi.ecole {
                        Text(ecole).font(.subheadline).foregroundStyle(Jeton.texte2)
                    }
                } else {
                    Text("Compte Survol").font(.headline).foregroundStyle(Jeton.texte)
                }
            }
        }
        .accessibilityElement(children: .combine)
    }
}

/// Les composants libres que l'éditeur de notes utilise (`LICENCES-TIERS.txt`, § 1.2). L'app elle-même n'embarque
/// aucune bibliothèque tierce.
struct EcranLicences: View {
    private struct Composant: Identifiable {
        let nom: String
        let auteurs: String
        var id: String { nom }
    }

    private static let composants = [
        Composant(nom: "ProseMirror", auteurs: "Marijn Haverbeke et contributeurs"),
        Composant(nom: "orderedmap, rope-sequence, w3c-keyname", auteurs: "Marijn Haverbeke"),
        Composant(nom: "markdown-it, mdurl", auteurs: "Vitaly Puzrin, Alex Kocharin"),
        Composant(nom: "punycode.js, uc.micro", auteurs: "Mathias Bynens"),
    ]

    private static let texteComplet = URL(string: "https://github.com/moreauremi/dashu/blob/v1/LICENCES-TIERS.txt")!

    var body: some View {
        List {
            Section {
                ForEach(Self.composants) { composant in
                    VStack(alignment: .leading) {
                        Text(composant.nom).foregroundStyle(Jeton.texte)
                        Text("\(composant.auteurs) · licence MIT").font(.subheadline).foregroundStyle(Jeton.texte2)
                    }
                    .accessibilityElement(children: .combine)
                }
            } header: {
                EnTete(titre: "Éditeur de notes")
            } footer: {
                Text("Survol n’embarque aucune bibliothèque tierce. L’éditeur de notes, la page que Survol affiche dans l’app, utilise ces composants libres.").foregroundStyle(Jeton.texte2)
            }
            Section {
                LigneExterne(titre: "Texte complet des licences", adresse: Self.texteComplet)
            }
        }
        .accessibilityIdentifier("ecran-licences")
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(Jeton.fond)
        .navigationTitle("Licences")
        .navigationBarTitleDisplayMode(.inline)
        .hautDePage()
    }
}
