import SurvolKit
import SwiftUI

/// La couleur d'un espace, d'après la clé que donne le serveur (`orange`, `teal`…, `src/spaces/mod.rs`).
/// Elle suit le thème, comme celles de `Jeton`. Une couleur dit l'espace, jamais une action.
struct CouleurEspace: ShapeStyle {
    enum Usage {
        /// Pastilles, points, barres.
        case vive
        /// Texte et icônes : 4,5:1 au moins sur les cartes et sur le fond.
        case texte
        /// Fond d'un bloc de l'agenda.
        case bloc
    }

    let cle: String
    var usage: Usage = .vive

    func resolve(in environnement: EnvironmentValues) -> Color {
        let sombre = environnement.colorScheme == .dark
        let (vive, clair, fonce) = Self.palette[cle] ?? Self.neutre
        switch usage {
        case .vive: return Color(hexa: vive)
        case .texte: return Color(hexa: sombre ? fonce : clair)
        case .bloc: return Color(hexa: vive).opacity(sombre ? 0.26 : 0.17)
        }
    }

    /// L'accent de l'app dans cet espace (`teinteDeLEspace`) : la couleur du texte, lisible sur les deux fonds. Dynamique,
    /// car le verre passe du clair au sombre selon ce qui défile dessous. `nil` : couleur inconnue, l'app garde son bleu.
    static func accent(_ cle: String?) -> Color? {
        guard let cle, let (_, clair, fonce) = palette[cle] else { return nil }
        return Color(uiColor: UIColor { UIColor(Color(hexa: $0.userInterfaceStyle == .dark ? fonce : clair)) })
    }

    /// Vive, texte en clair, texte en sombre (`static/css/app.css`, `--orange` et suivantes).
    private static let palette: [String: (Int, Int, Int)] = [
        "orange": (0xE8641C, 0xB83C0A, 0xF0894A),
        "blue": (0x4A7BEE, 0x2F5FD0, 0x7AA2FF),
        "green": (0x2F9E4B, 0x1F7A36, 0x4FD16B),
        "violet": (0x9B52E8, 0x8A3FD6, 0xC48BFF),
        "rose": (0xD9467F, 0xB0245E, 0xF28CB6),
        "teal": (0x10A3AE, 0x0A6B74, 0x58C6CF),
    ]
    private static let neutre = (0x8A847B, 0x5F5B55, 0x98989F)
}

private extension Color {
    init(hexa: Int) {
        self.init(
            .sRGB,
            red: Double(hexa >> 16 & 0xFF) / 255,
            green: Double(hexa >> 8 & 0xFF) / 255,
            blue: Double(hexa & 0xFF) / 255
        )
    }
}

/// Le point de couleur d'un espace. Décoratif : le nom de l'espace est toujours écrit à côté.
struct PointEspace: View {
    let couleur: String
    @ScaledMetric(relativeTo: .footnote) private var taille: CGFloat = 9

    var body: some View {
        Circle()
            .fill(CouleurEspace(cle: couleur))
            .frame(width: taille, height: taille)
            .accessibilityHidden(true)
    }
}

/// Le disque d'un espace, avec son icône (clés de `src/spaces/mod.rs`, `ICONS`). Décoratif, comme le point.
struct PastilleEspace: View {
    let espace: Espace
    @ScaledMetric(relativeTo: .body) private var taille: CGFloat = 38
    @Environment(\.colorScheme) private var theme

    var body: some View {
        Image(systemName: Self.symbole(espace.icon))
            .font(.body)
            .foregroundStyle(theme == .dark ? Color.black : .white)
            .frame(width: taille, height: taille)
            .background(CouleurEspace(cle: espace.color, usage: theme == .dark ? .texte : .vive), in: .circle)
            .accessibilityHidden(true)
    }

    static func symbole(_ cle: String) -> String { symboles[cle] ?? "house" }

    static let symboles = [
        "home": "house", "building": "building.2", "work": "briefcase", "school": "graduationcap",
        "book": "book", "code": "chevron.left.forwardslash.chevron.right", "users": "person.2",
        "heart": "heart", "dumbbell": "dumbbell", "music": "music.note", "plane": "airplane", "folder": "folder",
    ]
}
