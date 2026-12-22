import SwiftUI

/// Les écrans qu'on ouvre depuis Plus, par `NavigationLink(value:)` : un seul `navigationDestination`, dans `EcranPlus`.
enum DestinationReglages: Hashable {
    case reglages, compte, espaces, modules, barre, rappels, licences, suppression, appareils, corbeille
    case candidatures
    /// La couleur d'un espace, par son slug.
    case couleur(String)
}

/// Les pages publiques du site, ouvertes dans Safari (jamais dans l'app : DESIGN.md, App Store 4.2).
enum PagesDuSite {
    static func url(_ chemin: String, serveur: URL) -> URL {
        URL(string: chemin, relativeTo: serveur)?.absoluteURL ?? serveur
    }
}

/// Une ligne qui ouvre une page hors de l'app : Safari, ou Mail pour une adresse `mailto:`.
struct LigneExterne: View {
    let titre: String
    var symbole: String?
    var detail: String?
    let adresse: URL
    var ouvre = "Safari"

    var body: some View {
        Link(destination: adresse) {
            HStack(spacing: 12) {
                // Un `Label`, comme les lignes voisines : la liste aligne les icônes et les titres.
                if let symbole {
                    Label { textes } icon: { Image(systemName: symbole).foregroundStyle(Jeton.texte) }
                } else {
                    textes
                }
                Spacer(minLength: 8)
                Image(systemName: "arrow.up.right")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(Jeton.texte3)
                    .accessibilityHidden(true)
            }
            .contentShape(Rectangle())
        }
        .accessibilityHint("S’ouvre dans \(ouvre)")
    }

    private var textes: some View {
        VStack(alignment: .leading) {
            Text(titre).foregroundStyle(Jeton.texte)
            if let detail {
                Text(detail).font(.subheadline).foregroundStyle(Jeton.texte2)
            }
        }
    }
}

/// La photo du compte dans un disque, ou son initiale.
struct PastilleCompte: View {
    let nom: String
    var photo: UIImage?
    @ScaledMetric(relativeTo: .title2) private var taille: CGFloat = 44

    /// La première lettre du nom, en capitale ; `nil` sans nom.
    static func initiale(_ nom: String) -> String? {
        nom.first(where: \.isLetter).map { String($0).uppercased() }
    }

    var body: some View {
        Group {
            if let photo {
                Image(uiImage: photo).resizable().scaledToFill()
            } else if let initiale = Self.initiale(nom) {
                Text(initiale).font(.title3.weight(.semibold))
            } else {
                Image(systemName: "person.fill")
            }
        }
        .foregroundStyle(Jeton.texte)
        .frame(width: taille, height: taille)
        .background(Jeton.separateur, in: .circle)
        .clipShape(.circle)
        .accessibilityHidden(true)
    }
}
