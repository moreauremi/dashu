import SurvolKit
import SwiftUI

/// La séance : une grande carte qu'on retourne, puis « Je savais » ou « À revoir », au bouton ou en glissant la carte
/// à droite ou à gauche. La suivante est déjà dessous, et répond pendant que l'autre s'en va. Tout marche sans réseau.
struct EcranSeance: View {
    @Bindable var modele: ModeleRevisions

    @State private var seance: SeanceFiches
    @State private var retournee: Bool
    /// Les cartes répondues qui sortent encore de l'écran.
    @State private var departs: [CartePartie] = []
    /// À la fin, on demande au serveur les fiches ratées.
    @State private var recherche = false
    /// Quand reviennent les fiches vues ; `nil` tant que le serveur ne l'a pas dit.
    @State private var retours: [RetourDeFiches]?
    @Environment(\.dismiss) private var fermer
    @Environment(\.accessibilityReduceMotion) private var calme

    init(modele: ModeleRevisions) {
        self.modele = modele
        // Quittée en route : la même fiche, du même côté.
        _seance = State(initialValue: modele.interrompue?.seance ?? SeanceFiches(fiches: modele.aFaire))
        _retournee = State(initialValue: modele.interrompue?.retournee ?? false)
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
                if seance.courante != nil { reponses } else { suite }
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
        modele.garder(seance, retournee: retournee)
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
        modele.garder(seance, retournee: false)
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
            Button { retourner() } label: { libelle("Voir la réponse") }.buttonStyle(.plein)
        }
    }

    @ViewBuilder
    private var choix: some View {
        Button { repondre(sait: false, depuis: .zero) } label: { libelle("À revoir") }.buttonStyle(.glass)
        Button { repondre(sait: true, depuis: .zero) } label: { libelle("Je savais") }.buttonStyle(.plein)
    }

    private func libelle(_ texte: String) -> some View {
        Text(texte).font(.headline).lineLimit(1).fixedSize().frame(maxWidth: .infinity, minHeight: 40)
    }

    // MARK: La fin

    private var fin: some View {
        ScrollView {
            VStack(spacing: 24) {
                VStack(spacing: 8) {
                    Image(systemName: "checkmark.circle").font(.largeTitle).foregroundStyle(Jeton.succes).accessibilityHidden(true)
                    Text(seance.aRevoir == 0 ? "Tout est su" : "Séance terminée").font(.title2.weight(.semibold)).foregroundStyle(Jeton.texte)
                    Text(seance.bilan).foregroundStyle(Jeton.texte2)
                }
                .multilineTextAlignment(.center)
                .accessibilityElement(children: .combine)
                if let retours, !retours.isEmpty { quand(retours).transition(.opacity) }
                if modele.horsLigne {
                    Text("Tes réponses partiront au retour du réseau. Survol dira alors quand ces fiches reviennent.")
                        .font(.footnote)
                        .foregroundStyle(Jeton.texte2)
                        .multilineTextAlignment(.center)
                }
            }
            .padding(.vertical, 24)
            .frame(maxWidth: .infinity)
        }
        .scrollBounceBehavior(.basedOnSize)
        .task {
            recherche = true
            await modele.finirLesEnvois()
            await modele.charger()
            let dits = await modele.retours(seance)
            withAnimation(.smooth) {
                retours = dits
                recherche = false
            }
        }
    }

    /// « Demain : 6 fiches » : ce qui revient, et quand.
    private func quand(_ retours: [RetourDeFiches]) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("Elles reviennent").font(.headline).foregroundStyle(Jeton.texte).padding(.bottom, 8)
                .accessibilityAddTraits(.isHeader)
            ForEach(retours) { retour in
                Divider()
                LabeledContent {
                    Text(retour.nombre == 1 ? "1 fiche" : "\(retour.nombre) fiches").monospacedDigit()
                } label: {
                    let jour = retour.jour.relatif(a: Paris.jour(Date()))
                    Text(jour.prefix(1).uppercased() + jour.dropFirst())
                }
                .foregroundStyle(Jeton.texte)
                .frame(minHeight: 44)
            }
        }
        .padding(16)
        .background(Jeton.carte, in: .rect(cornerRadius: 20))
    }

    /// Les fiches ratées, et la suite au-delà de cinquante, viennent du serveur ; le bouton a déjà sa place en attendant.
    @ViewBuilder
    private var suite: some View {
        let encore = !modele.aFaire.isEmpty || (recherche && seance.aRevoir > 0)
        VStack(spacing: 12) {
            if encore {
                Button {
                    retours = nil
                    withAnimation(.smooth) { seance = SeanceFiches(fiches: modele.aFaire) }
                } label: { libelle("Continuer") }
                    .buttonStyle(.plein)
                    .disabled(modele.aFaire.isEmpty)
                Button { fermer() } label: { libelle("Terminer") }.buttonStyle(.glass)
            } else {
                Button { fermer() } label: { libelle("Terminer") }.buttonStyle(.plein)
            }
        }
    }
}
