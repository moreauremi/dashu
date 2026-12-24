import SurvolKit
import SwiftUI

/// Une tâche dans la liste : la case, le titre, et ses puces qui passent à la ligne.
struct LigneTache: View {
    let tache: Tache
    /// Montré dans la vue d'ensemble seulement.
    let espace: Espace?
    let aujourdhui: Jour
    /// Absent en lecture seule.
    let cocher: (() -> Void)?
    /// Le jour que dit déjà le titre de la section : la puce ne garde que l'heure. VoiceOver dit toujours tout.
    var sousLeJour: Jour?

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 4) {
            // 44 points à toucher, mais l'air de la ligne se compte depuis le texte.
            CaseACocher(cochee: tache.done, action: cocher)
                .padding(.vertical, -10)
            VStack(alignment: .leading, spacing: 6) {
                Text(tache.title)
                    .font(.body)
                    .strikethrough(tache.done)
                    .foregroundStyle(tache.done ? Jeton.texte2 : Jeton.texte)
                puces
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .contentShape(.rect)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(lecture)
        .accessibilityAddTraits(.isButton)
        .accessibilityHint("Ouvre la tâche")
        .accessibilityActions {
            if let cocher { Button(tache.done ? "Décocher" : "Cocher", action: cocher) }
        }
    }

    /// Le serveur ne l'a pas encore (`AjoutsDeTaches`).
    private var attente: (texte: String, symbole: String)? {
        switch AjoutsDeTaches.deLApp.marque(tache.id) {
        case .enAttente: ("en attente", "icloud.and.arrow.up")
        case .aReessayer: ("à réessayer", "exclamationmark.arrow.circlepath")
        case nil: nil
        }
    }

    private var enRetard: Bool { Self.enRetard(tache, aujourdhui: aujourdhui) }

    nonisolated private static func enRetard(_ tache: Tache, aujourdhui: Jour) -> Bool { !tache.done && tache.due_date.map { $0 < aujourdhui } == true }

    private var echeance: String? { Self.echeance(tache, aujourdhui: aujourdhui, sousLeJour: sousLeJour) }

    /// « demain · 14:00 », ou « 14:00 » sous le titre « Demain » ; « 20 déc. » en retard, pour tenir sur une rangée.
    nonisolated static func echeance(_ tache: Tache, aujourdhui: Jour, sousLeJour: Jour?) -> String? {
        guard let jour = tache.due_date else { return nil }
        let heure = tache.due_time?.description
        if jour == sousLeJour { return heure }
        return jour.relatif(a: aujourdhui, sansJour: enRetard(tache, aujourdhui: aujourdhui)) + (heure.map { " · \($0)" } ?? "")
    }

    private var sousTaches: String? {
        tache.items.isEmpty ? nil : "\(tache.items.count { $0.done })/\(tache.items.count)"
    }

    private var repetition: Repetition { Repetition(regle: tache.repeat) }

    @ViewBuilder
    private var puces: some View {
        if attente != nil || echeance != nil || sousTaches != nil || espace != nil || tache.priority != .normal || repetition != .jamais {
            ALaLigne(espacement: 6) {
                if let attente { Puce(texte: attente.texte, symbole: attente.symbole) }
                if let echeance {
                    Puce(texte: echeance, symbole: "clock", couleur: enRetard ? Jeton.danger : Jeton.texte2)
                }
                if tache.priority != .normal {
                    Puce(texte: tache.priority.titre, symbole: tache.priority == .high ? "exclamationmark.triangle" : "arrow.down")
                }
                if let sousTaches { Puce(texte: sousTaches, symbole: "checklist") }
                if repetition != .jamais { Puce(texte: repetition.enPuce, symbole: "repeat") }
                if let espace { Puce(texte: espace.name, espace: espace.color) }
            }
        }
    }

    /// « Relire le dossier E5, échéance aujourd’hui à 17:00, priorité haute, espace École, à faire »
    private var lecture: String {
        var morceaux = [tache.title]
        if let jour = tache.due_date {
            morceaux.append((enRetard ? "en retard, " : "") + "échéance \(jour.relatif(a: aujourdhui))"
                + (tache.due_time.map { " à \($0)" } ?? ""))
        }
        if tache.priority != .normal { morceaux.append("priorité \(tache.priority.titre.lowercased())") }
        if !tache.items.isEmpty {
            morceaux.append("\(tache.items.count { $0.done }) sous-tâches faites sur \(tache.items.count)")
        }
        if repetition != .jamais { morceaux.append("se répète \(repetition.texte)") }
        if let espace { morceaux.append("espace \(espace.name)") }
        morceaux.append(tache.status.titre.lowercased())
        if let attente { morceaux.append(attente.texte) }
        return morceaux.joined(separator: ", ")
    }
}

/// La case dessinée est petite, la zone à toucher fait 44 points.
struct CaseACocher: View {
    let cochee: Bool
    /// Absent en lecture seule : la case se lit, sans se toucher.
    let action: (() -> Void)?

    var body: some View {
        Button { action?() } label: {
            Image(systemName: cochee ? "checkmark.square.fill" : "square")
                .font(.title2)
                .foregroundStyle(cochee ? AnyShapeStyle(.tint) : AnyShapeStyle(Jeton.texte2))
                .contentTransition(.symbolEffect(.replace))
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .disabled(action == nil)
        .accessibilityLabel(cochee ? "Décocher" : "Cocher")
        .accessibilityValue(cochee ? "cochée" : "non cochée")
    }
}

private struct Puce: View {
    let texte: String
    var symbole: String?
    var couleur = Jeton.texte2
    var espace: String?

    @Environment(\.colorSchemeContrast) private var contraste

    var body: some View {
        HStack(spacing: 4) {
            if let espace { PointEspace(couleur: espace) }
            if let symbole { Image(systemName: symbole).imageScale(.small) }
            Text(texte).monospacedDigit().contentTransition(.numericText())
        }
        .font(.footnote)
        .foregroundStyle(couleur)
        .padding(.horizontal, 8)
        .padding(.vertical, 3)
        .background(.fill.tertiary, in: .capsule)
        .overlay {
            if contraste == .increased { Capsule().strokeBorder(couleur, lineWidth: 1) }
        }
    }
}

/// Des vues côte à côte, qui passent à la ligne quand la place manque (très grand texte compris).
struct ALaLigne: Layout {
    var espacement: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        ranger(subviews, largeur: proposal.width ?? .infinity).taille
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let cadres = ranger(subviews, largeur: bounds.width).cadres
        for (vue, cadre) in zip(subviews, cadres) {
            vue.place(
                at: CGPoint(x: bounds.minX + cadre.minX, y: bounds.minY + cadre.minY),
                proposal: ProposedViewSize(cadre.size)
            )
        }
    }

    private func ranger(_ vues: Subviews, largeur: CGFloat) -> (cadres: [CGRect], taille: CGSize) {
        var cadres: [CGRect] = []
        var coin = CGPoint.zero
        var hauteur: CGFloat = 0
        var plusLarge: CGFloat = 0
        for vue in vues {
            // Une puce plus large que la ligne prend toute la ligne, et son texte se replie.
            var taille = vue.sizeThatFits(.unspecified)
            if taille.width > largeur { taille = vue.sizeThatFits(ProposedViewSize(width: largeur, height: nil)) }
            if coin.x > 0, coin.x + taille.width > largeur {
                coin = CGPoint(x: 0, y: coin.y + hauteur + espacement)
                hauteur = 0
            }
            cadres.append(CGRect(origin: coin, size: taille))
            coin.x += taille.width + espacement
            hauteur = max(hauteur, taille.height)
            plusLarge = max(plusLarge, cadres[cadres.count - 1].maxX)
        }
        return (cadres, CGSize(width: plusLarge, height: coin.y + hauteur))
    }
}
