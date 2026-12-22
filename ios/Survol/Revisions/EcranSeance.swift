import SurvolKit
import SwiftUI

/// La séance : une grande carte qu'on retourne, puis « Je savais » ou « À revoir », au bouton ou en glissant la carte
/// à droite ou à gauche. La suivante est déjà dessous, et répond pendant que l'autre s'en va. Tout marche sans réseau.
struct EcranSeance: View {
    @Bindable var modele: ModeleRevisions

    @State private var seance: SeanceFiches
    @State private var retournee = false
    /// Les cartes répondues qui sortent encore de l'écran.
    @State private var departs: [CartePartie] = []
    /// À la fin, on demande au serveur les fiches ratées.
    @State private var recherche = false
    @Environment(\.dismiss) private var fermer
    @Environment(\.accessibilityReduceMotion) private var calme

    init(modele: ModeleRevisions) {
        self.modele = modele
        _seance = State(initialValue: SeanceFiches(fiches: modele.aFaire))
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 16) {
                if seance.courante != nil {
                    ProgressView(value: Double(seance.faites), total: Double(seance.fiches.count))
                        .accessibilityLabel("Avancement")
                        .accessibilityValue("Fiche \(seance.faites + 1) sur \(seance.fiches.count)")
                }
                ZStack {
                    if let courante = seance.courante {
                        PileDeCartes(
                            courante: courante, suivante: suivante, retournee: retournee, calme: calme,
                            retourner: { retourner() }, repondre: { repondre(sait: $0, depuis: $1) }
                        )
                    } else {
                        fin
                    }
                    ForEach(departs) { partie in
                        CarteQuiPart(partie: partie, calme: calme) { departs.removeAll { $0.id == partie.id } }
                    }
                }
                .frame(maxHeight: .infinity)
                if seance.courante != nil { reponses }
            }
            .frame(maxWidth: 560)
            .padding()
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Jeton.fond)
            .navigationTitle(seance.courante == nil ? "Séance" : "\(seance.faites + 1) sur \(seance.fiches.count)")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(role: .close) { fermer() }.tint(Jeton.texte).accessibilityLabel("Quitter la séance")
                }
            }
        }
        .overlay(alignment: .bottom) { VueAvis(avis: $modele.avis) }
        .sensoryFeedback(.success, trigger: seance.courante == nil) { _, finie in finie }
    }

    private var suivante: FicheSeance? {
        seance.faites + 1 < seance.fiches.count ? seance.fiches[seance.faites + 1] : nil
    }

    // MARK: Les gestes

    private func retourner() {
        guard let fiche = seance.courante else { return }
        // Un ressort : retoucher la carte en plein tour la ramène d'où elle est.
        withAnimation(calme ? .easeInOut(duration: 0.2) : .spring(duration: 0.5, bounce: 0.2)) { retournee.toggle() }
        AccessibilityNotification.Announcement(retournee ? "Réponse : \(fiche.answer)" : "Question : \(fiche.question)").post()
    }

    /// `depuis` : là où le doigt a lâché la carte.
    private func repondre(sait: Bool, depuis: CGSize) {
        guard retournee, let fiche = seance.courante else { return }
        modele.repondre(fiche, sait: sait)
        departs.append(CartePartie(fiche: fiche, sait: sait, depuis: depuis))
        withAnimation(.smooth) {
            seance.repondre(sait: sait)
            retournee = false
        }
        AccessibilityNotification.Announcement(seance.courante.map { "Question : \($0.question)" } ?? seance.bilan).post()
    }

    @ViewBuilder
    private var reponses: some View {
        if retournee {
            // L'un sous l'autre en très grand texte ; même ordre que les gestes : à gauche, à revoir.
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 12) { choix }
                VStack(spacing: 12) { choix }
            }
        } else {
            Button { retourner() } label: { libelle("Voir la réponse") }.buttonStyle(.glassProminent)
        }
    }

    @ViewBuilder
    private var choix: some View {
        Button { repondre(sait: false, depuis: .zero) } label: { libelle("À revoir") }.buttonStyle(.glass)
        Button { repondre(sait: true, depuis: .zero) } label: { libelle("Je savais") }.buttonStyle(.glassProminent)
    }

    private func libelle(_ texte: String) -> some View {
        Text(texte).font(.headline).lineLimit(1).fixedSize().frame(maxWidth: .infinity, minHeight: 40)
    }

    // MARK: La fin

    private var fin: some View {
        ContentUnavailableView {
            Label(seance.aRevoir == 0 ? "Tout est su" : "Séance terminée", systemImage: "checkmark.circle")
        } description: {
            Text(seance.bilan)
            if modele.horsLigne { Text("Tes réponses partiront au retour du réseau.") }
        } actions: {
            // Les fiches ratées, et la suite au-delà de cinquante, viennent du serveur ; le bouton a déjà sa place.
            if !modele.aFaire.isEmpty || (recherche && seance.aRevoir > 0) {
                Button("Continuer") { withAnimation(.smooth) { seance = SeanceFiches(fiches: modele.aFaire) } }
                    .buttonStyle(.glassProminent)
                    .disabled(modele.aFaire.isEmpty)
            }
            Button("Terminer") { fermer() }.buttonStyle(.glass)
        }
        .task {
            recherche = true
            await modele.finirLesEnvois()
            await modele.charger()
            withAnimation { recherche = false }
        }
    }
}
