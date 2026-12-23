import SurvolKit
import SwiftUI
import UIKit

enum ActionMessage {
    case repondre, modifier, supprimer, signaler
    /// `nil` : retirer la mienne.
    case reagir(String?)
    /// Montrer le message cité.
    case viser(Int)
    /// Sur un envoi pas encore confirmé.
    case renvoyer(EnvoiMessage), reprendre(EnvoiMessage), renoncer(EnvoiMessage)
}

/// Un message du fil : le jour s'il change, le nom (en groupe) et l'heure, la bulle, ses réactions et « Lu ».
struct LigneMessage: View {
    let ligne: FilMessages.Ligne
    let moi: Int
    let groupe: Bool
    /// Combien l'ont lu, sous mon dernier message.
    let lecteurs: Int?
    /// Répondre, réagir et modifier sont possibles.
    let ecriture: Bool
    let signalable: Bool
    /// On vient de rejoindre ce message depuis une citation.
    let vise: Bool
    let serveur: URL
    let faire: (ActionMessage, Message) -> Void

    @Environment(\.dynamicTypeSize) private var tailleDuTexte
    @Environment(\.accessibilityReduceMotion) private var sansMouvement

    private var message: Message { ligne.message }
    private var mien: Bool { message.author?.id == moi }
    private var maReaction: String? { message.reaction(de: moi) }

    var body: some View {
        VStack(spacing: 4) {
            if let jour = ligne.nouveauJour {
                Text(nom(jour))
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(Jeton.texte2)
                    .padding(.vertical, 12)
                    .accessibilityAddTraits(.isHeader)
            }
            if let evenement = message.event {
                Text(phrase(evenement))
                    .font(.footnote)
                    .foregroundStyle(Jeton.texte2)
                    .multilineTextAlignment(.center)
                    .padding(.vertical, 8)
            } else {
                contenu
            }
        }
        .frame(maxWidth: .infinity)
    }

    /// Comme dans le menu de l'appui long : ni un message supprimé, ni un envoi pas confirmé, ni une ligne d'événement.
    private var peutRepondre: Bool { ecriture && !message.deleted && ligne.envoi == nil && message.event == nil }

    private var contenu: some View {
        HStack(alignment: .top, spacing: 8) {
            if groupe, !mien, !tailleDuTexte.isAccessibilitySize {
                PastillePersonne(initiales: message.author?.initials ?? "", couleur: message.author?.color ?? "", taille: 30)
                    .opacity(ligne.suite ? 0 : 1)
            }
            VStack(alignment: mien ? .trailing : .leading, spacing: 4) {
                if !ligne.suite { entete }
                bulle
                if !message.reactions.isEmpty { reactions.transition(pose) }
                if let envoi = ligne.envoi { EtatEnvoi(envoi: envoi) { faire($0, message) } }
                if let lecteurs {
                    Text(groupe ? "Lu par \(lecteurs)" : "Lu")
                        .font(.footnote)
                        .monospacedDigit()
                        .contentTransition(.numericText())
                        .foregroundStyle(Jeton.texte2)
                        .transition(.opacity)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: mien ? .trailing : .leading)
        .padding(mien ? .leading : .trailing, tailleDuTexte.isAccessibilitySize ? 0 : 48)
        .padding(.top, ligne.suite ? 0 : 8)
    }

    private var entete: some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            if groupe, !mien { Text(message.nom).fontWeight(.semibold).foregroundStyle(Jeton.texte) }
            Text(message.horodatage.heure.description).monospacedDigit().foregroundStyle(Jeton.texte2)
        }
        .font(.footnote)
        // La bulle dit déjà qui et quand.
        .accessibilityHidden(true)
    }

    private var bulle: some View {
        // Une seule fois par rendu : la bulle, sa lecture et son menu s'en servent.
        let texte = LiensMessage.texte(message.text, serveur: serveur)
        return Bulle(
            texte: message.deleted ? AttributedString("Message supprimé") : texte,
            citation: message.deleted ? nil : message.reply_to,
            mien: mien, efface: message.deleted, modifie: message.edited && !message.deleted, serveur: serveur,
            viser: { faire(.viser($0), message) }
        )
        .overlay { Bulle.forme(mien: mien).stroke(.tint, lineWidth: 2).opacity(vise ? 1 : 0) }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(lu(texte))
        .modifier(GlisserPourRepondre(possible: peutRepondre) { faire(.repondre, message) })
        .contextMenu { menu(texte) }
        .accessibilityActions { boutons(texte) }
    }

    /// « Hugo Lambert, 14:05. En réponse à … Texte. Modifié »
    private func lu(_ texte: AttributedString) -> String {
        var parties = ["\(mien ? "Toi" : message.nom), \(message.horodatage.heure)"]
        if message.deleted {
            parties.append("Message supprimé")
        } else {
            if let cite = message.reply_to {
                parties.append("En réponse à \(cite.name) : \(LiensMessage.apercu(cite.text, serveur: serveur))")
            }
            parties.append(String(texte.characters))
            if message.edited { parties.append("Modifié") }
        }
        return parties.joined(separator: ". ")
    }

    // MARK: Le menu de l'appui long

    @ViewBuilder
    private func menu(_ texte: AttributedString) -> some View {
        if ecriture, !message.deleted, ligne.envoi == nil {
            Picker("Réagir", selection: Binding(get: { maReaction ?? "" }, set: { faire(.reagir($0), message) })) {
                ForEach(Message.emojis, id: \.self) { emoji in
                    Label { Text(emoji) } icon: { Image(uiImage: Self.image(emoji)) }.tag(emoji)
                }
            }
            .pickerStyle(.palette)
        }
        boutons(texte)
    }

    /// Les mêmes gestes, un par un, pour VoiceOver.
    @ViewBuilder
    private func boutons(_ texte: AttributedString) -> some View {
        if message.deleted {
            EmptyView()
        } else if let envoi = ligne.envoi {
            // Pendant qu'il part, il est trop tard ou trop tôt.
            if envoi.etat == .echec { GestesEnvoi(envoi: envoi) { faire($0, message) } }
        } else {
            gestes(texte)
        }
    }

    @ViewBuilder
    private func gestes(_ texte: AttributedString) -> some View {
        if ecriture {
            if maReaction != nil {
                Button("Retirer ma réaction", systemImage: "minus.circle") { faire(.reagir(nil), message) }
            }
            Button("Répondre", systemImage: "arrowshape.turn.up.left") { faire(.repondre, message) }
        }
        // Déjà un lien dans la bulle ; VoiceOver l'atteint ici.
        if let lien = texte.runs.compactMap({ $0.link }).first {
            Link(destination: lien) { Label("Ouvrir le lien", systemImage: "arrow.up.right") }
        }
        Button("Copier le texte", systemImage: "doc.on.doc") { UIPasteboard.general.string = message.text }
        if mien {
            if ecriture { Button("Modifier", systemImage: "pencil") { faire(.modifier, message) } }
            Button("Supprimer", systemImage: "trash", role: .destructive) { faire(.supprimer, message) }.tint(Jeton.danger)
        } else if signalable {
            Button("Signaler ce message", systemImage: "flag") { faire(.signaler, message) }
        }
    }

    /// La palette du système ne montre que des images.
    private static func image(_ emoji: String) -> UIImage {
        let texte = NSAttributedString(string: emoji, attributes: [.font: UIFont.preferredFont(forTextStyle: .title2)])
        return UIGraphicsImageRenderer(size: texte.size()).image { _ in texte.draw(at: .zero) }.withRenderingMode(.alwaysOriginal)
    }

    /// Une réaction se pose sur la bulle : elle grandit en arrivant, sans particules. Mouvement réduit : un fondu.
    private var pose: AnyTransition { sansMouvement ? .opacity : .scale(scale: 0.6).combined(with: .opacity) }

    private var reactions: some View {
        ALaLigne(espacement: 6) {
            ForEach(message.reactions) { reaction in
                let posee = reaction.emoji == maReaction
                Button { faire(.reagir(posee ? nil : reaction.emoji), message) } label: {
                    Text("\(reaction.emoji) \(reaction.users.count)")
                        .font(.footnote)
                        .monospacedDigit()
                        .contentTransition(.numericText())
                        .foregroundStyle(Jeton.texte)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 5)
                        .background(posee ? AnyShapeStyle(TintShapeStyle().opacity(0.22)) : AnyShapeStyle(Jeton.carte), in: .capsule)
                        .overlay { Capsule().strokeBorder(posee ? AnyShapeStyle(.tint) : AnyShapeStyle(Jeton.separateur)) }
                        .frame(minWidth: 44, minHeight: 44)
                        .contentShape(.rect)
                }
                .buttonStyle(.plain)
                .disabled(!ecriture)
                .accessibilityLabel("\(reaction.emoji), \(reaction.users.count)")
                .accessibilityHint(posee ? "Retire ta réaction" : "Ajoute la tienne")
                .accessibilityAddTraits(posee ? .isSelected : [])
                .transition(pose)
            }
        }
    }

    /// « Hier », « Jeu. 14 janv. »
    private func nom(_ jour: Jour) -> String {
        let texte = jour.relatif(a: Paris.jour(Date()))
        return texte.prefix(1).uppercased() + texte.dropFirst()
    }

    private func phrase(_ evenement: String) -> String {
        // À deux, personne ne rejoint un groupe : l'autre a accepté la demande.
        if !groupe, evenement == "rejoint" { return mien ? "Tu as accepté la demande" : "\(message.nom) a accepté ta demande" }
        let mots: (lui: String, toi: String, suite: String) = switch evenement {
        case "cree": ("a créé", "as créé", "le groupe")
        case "rejoint": ("a rejoint", "as rejoint", "le groupe")
        case "parti": ("a quitté", "as quitté", "le groupe")
        case "retire": ("a été retiré", "as été retiré", "du groupe")
        case "renomme": ("a renommé", "as renommé", "le groupe")
        default: ("a changé", "as changé", "le groupe")
        }
        return mien ? "Tu \(mots.toi) \(mots.suite)" : "\(message.nom) \(mots.lui) \(mots.suite)"
    }
}

/// La bulle de Survol : une carte, un coin droit du côté de qui parle, l'accent en teinte pour les miennes. Pas de queue.
struct Bulle: View {
    let texte: AttributedString
    var citation: CitationMessage?
    let mien: Bool
    var efface = false
    var modifie = false
    let serveur: URL
    var viser: ((Int) -> Void)?

    private var forme: UnevenRoundedRectangle { Self.forme(mien: mien) }

    static func forme(mien: Bool) -> UnevenRoundedRectangle {
        UnevenRoundedRectangle(
            topLeadingRadius: mien ? 18 : 4, bottomLeadingRadius: 18, bottomTrailingRadius: 18, topTrailingRadius: mien ? 4 : 18
        )
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if let citation { cite(citation) }
            Text(texte)
                .italic(efface)
                .foregroundStyle(efface ? Jeton.texte2 : Jeton.texte)
            if modifie { Text("modifié").font(.caption).foregroundStyle(Jeton.texte2) }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 9)
        .background { if mien { forme.fill(TintShapeStyle().opacity(0.18)) } else { forme.fill(Jeton.carte) } }
        .contentShape(.contextMenuPreview, forme)
    }

    private func cite(_ citation: CitationMessage) -> some View {
        Button {
            if let id = citation.id { viser?(id) }
        } label: {
            VStack(alignment: .leading, spacing: 2) {
                if !citation.name.isEmpty { Text(citation.name).fontWeight(.semibold) }
                Text(LiensMessage.apercu(citation.text, serveur: serveur)).lineLimit(2).multilineTextAlignment(.leading)
            }
            .font(.footnote)
            .foregroundStyle(Jeton.texte2)
            .padding(.leading, 10)
            .overlay(alignment: .leading) { Capsule().fill(.tint).frame(width: 3) }
        }
        .buttonStyle(.plain)
        .disabled(citation.id == nil || viser == nil)
    }
}

/// Sous un message pas encore confirmé : rien d'abord, puis une ligne si l'attente se sent. Sans réseau, l'app réessaie
/// seule et cette ligne ne change pas de hauteur ; un refus demande une décision, donc des boutons.
private struct EtatEnvoi: View {
    let envoi: EnvoiMessage
    let faire: (ActionMessage) -> Void
    @State private var lent = false

    var body: some View {
        VStack(alignment: .trailing, spacing: 4) {
            if let refus = envoi.refus {
                Label(refus, systemImage: "exclamationmark.circle").font(.footnote).foregroundStyle(Jeton.danger)
                HStack { GestesEnvoi(envoi: envoi, faire: faire) }
                    .labelStyle(.titleOnly)
                    .buttonStyle(.bordered)
                    .font(.footnote)
            } else if lent || envoi.etat == .echec {
                Text(envoi.etat == .echec ? "Pas encore envoyé : nouvel essai bientôt" : "Envoi…")
                    .font(.footnote)
                    .foregroundStyle(Jeton.texte2)
            }
        }
        .animation(.snappy, value: envoi.etat)
        .task {
            try? await Task.sleep(for: .seconds(1.5))
            withAnimation(.snappy) { lent = true }
        }
    }
}

private struct GestesEnvoi: View {
    let envoi: EnvoiMessage
    let faire: (ActionMessage) -> Void

    var body: some View {
        Button("Renvoyer", systemImage: "arrow.clockwise") { faire(.renvoyer(envoi)) }
        Button("Modifier", systemImage: "pencil") { faire(.reprendre(envoi)) }
        Button("Supprimer", systemImage: "trash", role: .destructive) { faire(.renoncer(envoi)) }.tint(Jeton.danger)
    }
}
