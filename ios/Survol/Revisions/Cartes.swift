import QuartzCore
import SurvolKit
import SwiftUI

/// La carte du dessus, qui suit le doigt, et la suivante qui grandit dessous. Le glisser vit ici : il ne redessine ni
/// la barre, ni les boutons.
struct PileDeCartes: View {
    let courante: FicheSeance
    let suivante: FicheSeance?
    let retournee: Bool
    let calme: Bool
    /// Une réponse vient d'être annulée : cette carte revient du côté où elle était partie.
    let retour: RetourDeCarte?
    let retourner: () -> Void
    /// Su ou non, et là où le doigt a lâché la carte.
    let repondre: (Bool, CGSize) -> Void

    private struct Glisse: Equatable {
        /// La carte tenue : la suivante n'hérite pas du retour de celle-ci.
        let fiche: Int
        let ecart: CGSize
    }

    /// Lâchée sans répondre, ou geste repris par le système : elle revient seule, d'un ressort.
    @GestureState(resetTransaction: Transaction(animation: .snappy)) private var glisse: Glisse?

    private var ecart: CGSize {
        guard let glisse, glisse.fiche == courante.id else { return .zero }
        return glisse.ecart
    }

    private var repondrait: Bool { retournee && abs(ecart.width) > CartePartie.seuil }

    private var pile: [FicheSeance] { suivante.map { [$0, courante] } ?? [courante] }

    var body: some View {
        ZStack {
            ForEach(pile) { fiche in carte(fiche, dessus: fiche.id == courante.id) }
        }
        // Le cran : lâchée ici, la carte est une réponse.
        .sensoryFeedback(.impact(weight: .light), trigger: repondrait) { _, repondrait in repondrait }
    }

    private func carte(_ fiche: FicheSeance, dessus: Bool) -> some View {
        let avance: CGFloat = dessus ? 1 : min(1, abs(ecart.width) / CartePartie.seuil)
        return DeuxFaces(fiche: fiche, reponse: dessus && retournee, calme: calme)
            .overlay(alignment: .top) { if dessus, retournee { Verdict(ecart: ecart.width) } }
            .contentShape(.rect(cornerRadius: 28))
            .scaleEffect(0.94 + 0.06 * avance)
            .offset(y: 14 * (1 - avance))
            .modifier(Tenue(ecart: dessus ? ecart : .zero, calme: calme))
            .onTapGesture(perform: retourner)
            // Simultané : un texte long défile encore de haut en bas.
            .simultaneousGesture(geste)
            .allowsHitTesting(dessus)
            .zIndex(dessus ? 1 : 0)
            // Répondue, elle laisse la place à `CarteQuiPart`, au même endroit.
            .transition(.asymmetric(insertion: entree(fiche), removal: .opacity.animation(.linear(duration: 0.01))))
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(retournee ? "Réponse : \(fiche.answer)" : "\(fiche.deck). Question : \(fiche.question)")
            .accessibilityHint(retournee ? "Revient à la question" : "Montre la réponse")
            .accessibilityAddTraits(.isButton)
            .accessibilityAction { retourner() }
            .accessibilityActions {
                if retournee {
                    Button("Je savais") { repondre(true, .zero) }
                    Button("À revoir") { repondre(false, .zero) }
                }
            }
            .accessibilityHidden(!dessus)
            .accessibilityIdentifier(dessus ? "carte" : "carte-suivante")
    }

    /// Un fondu ; une carte reprise revient d'où elle est partie, sauf mouvement réduit.
    private func entree(_ fiche: FicheSeance) -> AnyTransition {
        guard let retour, retour.fiche == fiche.id, !calme else { return .opacity }
        return .move(edge: retour.sait ? .trailing : .leading).combined(with: .opacity)
    }

    private var geste: some Gesture {
        DragGesture(minimumDistance: 12)
            .updating($glisse) { valeur, etat, _ in
                let t = valeur.translation
                // De haut en bas, c'est le texte qui défile.
                guard etat != nil || abs(t.width) > abs(t.height) else { return }
                // Sans avoir vu la réponse, on ne répond pas : la carte résiste.
                let suit: CGFloat = retournee ? 1 : 0.15
                etat = Glisse(fiche: courante.id, ecart: CGSize(width: t.width * suit, height: t.height * suit))
            }
            .onEnded { valeur in
                let t = valeur.translation
                let elan = valeur.predictedEndTranslation.width
                // Un doigt qui revient en arrière au dernier moment a changé d'avis.
                guard retournee, abs(t.width) > abs(t.height), t.width * elan > 0 else { return }
                if abs(t.width) > CartePartie.seuil || abs(elan) > 3 * CartePartie.seuil { repondre(t.width > 0, t) }
            }
    }
}

/// Une réponse annulée : la fiche, et le côté où la carte était partie (à droite si elle était sue).
struct RetourDeCarte: Equatable {
    let fiche: Int
    let sait: Bool
}

/// Une carte répondue, et l'endroit d'où elle part.
struct CartePartie: Identifiable {
    /// Au-delà, la carte lâchée est une réponse.
    static let seuil: CGFloat = 110

    let id = UUID()
    let fiche: FicheSeance
    let sait: Bool
    let depuis: CGSize
}

struct CarteQuiPart: View {
    let partie: CartePartie
    let calme: Bool
    let fini: () -> Void

    @State private var loin = false

    var body: some View {
        DeuxFaces(fiche: partie.fiche, reponse: true, calme: calme)
            .overlay(alignment: .top) { Verdict(ecart: partie.sait ? CartePartie.seuil : -CartePartie.seuil) }
            .modifier(Tenue(ecart: loin && !calme ? sortie : partie.depuis, calme: calme))
            .opacity(loin && calme ? 0 : 1)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
            .onAppear {
                withAnimation(calme ? .easeOut(duration: 0.2) : .smooth(duration: 0.45)) {
                    loin = true
                } completion: {
                    fini()
                }
            }
    }

    private var sortie: CGSize {
        CGSize(width: partie.sait ? 900 : -900, height: partie.depuis.height * 2)
    }
}

/// La carte là où la tient le doigt, un peu penchée comme une carte qu'on lance.
private struct Tenue: ViewModifier {
    let ecart: CGSize
    let calme: Bool

    func body(content: Content) -> some View {
        content
            .rotationEffect(.degrees(calme ? 0 : Double(ecart.width) / 24), anchor: .bottom)
            .offset(ecart)
    }
}

/// Ce que dira la carte si on la lâche ici.
private struct Verdict: View {
    let ecart: CGFloat

    var body: some View {
        let sait = ecart > 0
        Label(sait ? "Je savais" : "À revoir", systemImage: sait ? "checkmark" : "arrow.counterclockwise")
            .font(.headline)
            .foregroundStyle(sait ? Jeton.succes : Jeton.danger)
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
            .background(Jeton.fond, in: .capsule)
            .padding(.top, 16)
            .opacity(min(1, max(0, Double((abs(ecart) - 24) / (CartePartie.seuil - 24)))))
    }
}

/// Les deux côtés d'une même carte. Mouvement réduit : un fondu, sans rotation.
private struct DeuxFaces: View {
    let fiche: FicheSeance
    let reponse: Bool
    let calme: Bool

    private var angle: Double { reponse ? 180 : 0 }

    var body: some View {
        ZStack {
            FaceDeCarte(titre: fiche.deck, texte: fiche.question)
                .modifier(Tour(angle: calme ? 0 : angle, cote: 0))
                .opacity(calme && reponse ? 0 : 1)
            FaceDeCarte(titre: "Réponse", texte: fiche.answer)
                .modifier(Tour(angle: calme ? 180 : angle, cote: 180))
                .opacity(calme && !reponse ? 0 : 1)
        }
    }
}

/// L'exemple de la première ouverture : une vraie carte, à retourner sur place. Elle ne crée rien.
struct CarteAEssayer: View {
    @State private var retournee = false
    @ScaledMetric private var hauteur: CGFloat = 190
    @Environment(\.accessibilityReduceMotion) private var calme

    private let fiche = FicheSeance(exemple: "Touche-moi : quel port utilise HTTPS ?", reponse: "Le port 443.")

    var body: some View {
        Button {
            withAnimation(calme ? .easeInOut(duration: 0.2) : .spring(duration: 0.5, bounce: 0.2)) { retournee.toggle() }
        } label: {
            DeuxFaces(fiche: fiche, reponse: retournee, calme: calme).frame(height: hauteur).contentShape(.rect(cornerRadius: 28))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(retournee ? "Réponse : \(fiche.answer)" : fiche.question)
        .accessibilityHint("Exemple. \(retournee ? "Revient à la question" : "Montre la réponse")")
    }
}

/// Une face à l'angle exact du tour, en perspective. De dos, elle n'est pas là : le ressort peut dépasser ou repartir
/// en arrière, la bonne face se montre toujours, ce que deux opacités minutées ne garantissent pas.
private struct Tour: GeometryEffect {
    var angle: Double
    let cote: Double

    var animatableData: Double {
        get { angle }
        set { angle = newValue }
    }

    func effectValue(size: CGSize) -> ProjectionTransform {
        let radians = (angle - cote) * .pi / 180
        guard cos(radians) > 0 else { return ProjectionTransform(CGAffineTransform(translationX: 100_000, y: 0)) }
        var t = CATransform3DIdentity
        t.m34 = -1 / (2.5 * max(size.width, size.height, 1))
        t = CATransform3DRotate(t, CGFloat(radians), 0, 1, 0)
        t = CATransform3DTranslate(t, -size.width / 2, -size.height / 2, 0)
        let retour = ProjectionTransform(CGAffineTransform(translationX: size.width / 2, y: size.height / 2))
        return ProjectionTransform(t).concatenating(retour)
    }
}

private struct FaceDeCarte: View {
    let titre: String
    let texte: String

    var body: some View {
        VStack(spacing: 12) {
            Text(titre).font(.subheadline).foregroundStyle(Jeton.texte2).lineLimit(2)
            ViewThatFits(in: .vertical) {
                contenu
                ScrollView { contenu }
            }
            .frame(maxHeight: .infinity)
        }
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background {
            RoundedRectangle(cornerRadius: 28).fill(Jeton.carte).shadow(color: .black.opacity(0.1), radius: 14, y: 6)
        }
    }

    private var contenu: some View {
        Text(texte)
            .font(.title2)
            .foregroundStyle(Jeton.texte)
            .multilineTextAlignment(.center)
            .frame(maxWidth: .infinity)
    }
}
