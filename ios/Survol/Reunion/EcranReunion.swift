#if DEBUG
import AVFAudio
import Combine
import SurvolKit
import SwiftUI

/// L'essai du module Réunion (lot R0) : seulement dans l'app installée par Xcode. La version livrée ne le contient pas.
/// Plein écran : tant que l'écoute dure, on ne peut pas aller ailleurs dans l'app, et le signal reste sous les yeux.
/// `EcranPlus` pose la couverture sur sa pile, pas sur cette ligne : une ligne redessinée peut fermer la feuille « Prévenir ».
struct LienReunion: View {
    @Binding var ouvert: Bool

    var body: some View {
        Section {
            Button { ouvert = true } label: {
                Label("Réunion (essai)", systemImage: "waveform").foregroundStyle(Jeton.texte)
            }
        }
    }
}

struct EcranReunion: View {
    @State private var modele: ModeleReunion
    @State private var prevenir = false
    @State private var effacement = false
    @State private var position = ScrollPosition(edge: .bottom)
    @State private var enBas = true
    @Environment(\.dismiss) private var fermer

    init(cache: URL) { _modele = State(initialValue: ModeleReunion(cache: cache)) }

    var body: some View {
        NavigationStack {
            contenu
                .background(Jeton.fond)
                .safeAreaBar(edge: .top) { enHaut }
                .safeAreaBar(edge: .bottom) { commandes }
                .navigationTitle("Réunion")
                .navigationSubtitle("Essai")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    if modele.quittable {
                        ToolbarItem(placement: .cancellationAction) { Button(role: .close) { fermer() }.tint(Jeton.texte) }
                    }
                    if !modele.texte.vide {
                        ToolbarItem(placement: .topBarTrailing) {
                            Button("Tout effacer", role: .destructive) { effacement = true }
                                .tint(Jeton.danger)
                                .disabled(modele.fermeture || modele.etat == .preparation)
                        }
                    }
                }
        }
        .animation(.smooth, value: modele.etat)
        .sheet(isPresented: $prevenir) { FeuillePrevenir { Task { await modele.ecouter() } } }
        .confirmationDialog("Tout effacer ?", isPresented: $effacement, titleVisibility: .visible) {
            Button("Tout effacer", role: .destructive) { Task { await modele.toutEffacer() } }
            Button("Annuler", role: .cancel) {}
        } message: {
            Text("Le texte et les points sont effacés de cet iPhone, pour de bon.")
        }
        .task { await modele.ouvrir() }
        .modifier(Interruptions(modele: modele))
    }

    // MARK: Le texte

    @ViewBuilder
    private var contenu: some View {
        if modele.texte.vide, modele.etat == .repos {
            Accueil(modele: modele)
        } else {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 10) {
                    if modele.etat == .finie { resume }
                    ForEach(Array(modele.texte.passages.enumerated()), id: \.offset) { _, passage in
                        Text(passage.texte).foregroundStyle(Jeton.texte)
                    }
                    if let provisoire = modele.texte.provisoire {
                        Text(provisoire.texte)
                            .foregroundStyle(Jeton.texte2)
                            .accessibilityLabel("Encore provisoire : \(provisoire.texte)")
                    }
                    if modele.texte.vide {
                        Text(modele.etat == .finie ? "Rien n’a été entendu." : "Parle : le texte s’écrit ici. En gris, il peut encore changer.")
                            .foregroundStyle(Jeton.texte2)
                    }
                    if modele.etat == .finie || modele.estEnPause { mesures }
                }
                .textSelection(.enabled)
                .frame(maxWidth: 700, alignment: .leading)
                .frame(maxWidth: .infinity)
                .padding()
            }
            .scrollPosition($position)
            // Le texte défile seul, sauf si on est remonté lire.
            .defaultScrollAnchor(enBas && modele.etat != .finie ? .bottom : .top, for: .sizeChanges)
            .onScrollGeometryChange(for: Bool.self) { $0.contentSize.height - $0.visibleRect.maxY < 80 } action: { _, bas in enBas = bas }
            .onChange(of: modele.etat) { _, etat in
                // Le résumé est en haut : on y va, une fois l'écoute finie.
                if etat == .finie { withAnimation(.smooth) { position.scrollTo(edge: .top) } }
            }
            .overlay(alignment: .bottom) {
                if !enBas, modele.etat == .ecoute {
                    Button("Suivre le texte", systemImage: "arrow.down") { withAnimation(.snappy) { position.scrollTo(edge: .bottom) } }
                        .buttonStyle(.glass)
                        .padding(.bottom, 8)
                        .transition(.opacity)
                }
            }
        }
    }

    // MARK: Le résumé

    private var resume: some View {
        VStack(alignment: .leading, spacing: 10) {
            EnTete(titre: "Trois points")
            switch modele.resume {
            case .rien:
                if let empechement = ResumeReunion.empechement {
                    Text(empechement).foregroundStyle(Jeton.texte2)
                } else {
                    Button("Faire les trois points", systemImage: "list.bullet") { modele.resumer() }
                        .buttonStyle(.glassProminent)
                        .disabled(modele.fermeture || modele.texte.vide)
                }
            case .enCours:
                HStack(spacing: 10) {
                    ProgressView()
                    Text("L’iPhone lit le texte…").foregroundStyle(Jeton.texte2)
                }
            case .points(let points, let entier):
                ForEach(Array(points.enumerated()), id: \.offset) { _, point in
                    Label(point, systemImage: "circle.fill").labelStyle(Puce())
                }
                Text("Fait par une IA, à relire." + (entier ? "" : " Seule la fin du texte a été lue."))
                    .font(.footnote)
                    .foregroundStyle(Jeton.texte2)
                Button("Recommencer") { modele.resumer() }.frame(minHeight: 44)
            case .echec(let phrase):
                Text(phrase).foregroundStyle(Jeton.texte2)
                Button("Réessayer") { modele.resumer() }.frame(minHeight: 44)
            }
        }
        .foregroundStyle(Jeton.texte)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding()
        .background(Jeton.carte, in: .rect(cornerRadius: 20))
        .padding(.bottom, 8)
    }

    /// De quoi juger l'essai : le micro pris, et ce qui manque.
    private var mesures: some View {
        let ecoute = modele.duree(a: Date())
        let manque = ecoute - modele.texte.duree
        return VStack(alignment: .leading, spacing: 2) {
            Text("Écoute : \(Self.temps(ecoute)). Texte jusqu’à \(Self.temps(modele.texte.duree))\(manque > 15 ? ", il manque peut-être la fin" : "").")
            if modele.perdues >= 1 { Text("Son perdu : \(Int(modele.perdues)) s.") }
            if let micro = modele.nomDuMicro { Text("Micro : \(micro).") }
        }
        .font(.footnote)
        .monospacedDigit()
        .foregroundStyle(Jeton.texte2)
        .padding(.top, 8)
    }

    fileprivate static func temps(_ secondes: TimeInterval) -> String {
        Duration.seconds(secondes.rounded(.down)).formatted(.time(pattern: secondes >= 3600 ? .hourMinuteSecond : .minuteSecond))
    }

    // MARK: Le signal

    /// Toujours visible pendant l'écoute. Le rouge n'est que le point : un signal, pas un bouton.
    @ViewBuilder
    private var enHaut: some View {
        VStack(spacing: 6) {
            switch modele.etat {
            case .ecoute, .preparation:
                signal(modele.etat == .ecoute ? "Enregistrement en cours" : "Préparation…", Jeton.danger)
                if modele.etat == .ecoute {
                    Text("Préviens aussi les nouveaux.").font(.footnote).foregroundStyle(Jeton.texte2)
                }
            case .pause(let raison):
                signal("En pause, micro coupé", Jeton.texte2)
                if let raison { Text(raison).font(.footnote).foregroundStyle(Jeton.texte2).multilineTextAlignment(.center) }
            case .finie:
                Text("Le son n’a pas été gardé. Le texte est sur cet iPhone seulement.").font(.footnote).foregroundStyle(Jeton.texte2)
            case .repos:
                EmptyView()
            }
            if let erreur = modele.erreur {
                Text(erreur).font(.footnote).foregroundStyle(Jeton.danger).multilineTextAlignment(.center)
            }
        }
        .padding(.horizontal)
        .padding(.bottom, 8)
    }

    private func signal(_ mots: String, _ couleur: Color) -> some View {
        TimelineView(.periodic(from: .now, by: 1)) { instant in
            HStack(spacing: 8) {
                Image(systemName: "circle.fill")
                    .imageScale(.small)
                    .foregroundStyle(couleur)
                    .symbolEffect(.pulse, isActive: modele.etat == .ecoute)
                    .accessibilityHidden(true)
                if modele.etat == .ecoute { NiveauDeLaVoix(modele: modele) }
                Text(mots).fontWeight(.semibold)
                Text(Self.temps(modele.duree(a: instant.date))).monospacedDigit().contentTransition(.numericText())
            }
            .foregroundStyle(Jeton.texte)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .modifier(VerreLisible(forme: .capsule))
        .accessibilityElement(children: .combine)
    }

    // MARK: Les commandes

    private var commandes: some View {
        GlassEffectContainer {
            HStack(spacing: 16) {
                switch modele.etat {
                case .repos:
                    if modele.transcription == .prete { GrosBouton(titre: "Écouter", symbole: "mic.fill") { prevenir = true } }
                case .preparation:
                    ProgressView().controlSize(.large).frame(height: 76).accessibilityLabel("Préparation")
                case .ecoute:
                    GrosBouton(titre: "Pause", symbole: "pause.fill") { Task { await modele.suspendre() } }
                    GrosBouton(titre: "Arrêter", symbole: "stop.fill") { Task { await modele.terminer() } }
                case .pause:
                    GrosBouton(titre: "Reprendre", symbole: "mic.fill") { reprendre() }
                        .disabled(modele.transcription != .prete || modele.fermeture)
                    GrosBouton(titre: "Terminer", symbole: "checkmark") { Task { await modele.terminer() } }
                        .disabled(modele.fermeture)
                case .finie:
                    EmptyView()
                }
            }
        }
        .padding(.vertical, 8)
    }

    /// Après une fermeture de l'app, d'autres personnes sont peut-être là : on prévient de nouveau.
    private func reprendre() {
        if modele.retrouve { prevenir = true } else { Task { await modele.ecouter() } }
    }
}

/// Le micro entend : l'onde se remplit avec la voix, et reste vide dans le silence. À part : elle seule se redessine, dix fois
/// par seconde.
private struct NiveauDeLaVoix: View {
    let modele: ModeleReunion

    var body: some View {
        Image(systemName: "waveform", variableValue: modele.niveau)
            .foregroundStyle(Jeton.texte)
            .accessibilityHidden(true)
    }
}

/// Un rond de verre et son nom dessous.
private struct GrosBouton: View {
    let titre: String
    let symbole: String
    let action: () -> Void
    @Environment(\.isEnabled) private var actif

    var body: some View {
        Button(action: action) {
            VStack(spacing: 6) {
                Image(systemName: symbole)
                    .font(.system(size: 30, weight: .medium))
                    .foregroundStyle(actif ? AnyShapeStyle(.tint) : AnyShapeStyle(Jeton.texte3))
                    .frame(width: 76, height: 76)
                    .glassEffect(.regular.interactive(), in: .circle)
                Text(titre).font(.subheadline.weight(.semibold)).foregroundStyle(Jeton.texte)
            }
            .frame(minWidth: 96)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(titre)
    }
}

private struct Puce: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            configuration.icon.font(.system(.caption2)).imageScale(.small).foregroundStyle(.tint).accessibilityHidden(true)
            configuration.title
        }
    }
}

/// Avant la première écoute : ce que cet iPhone sait faire, et le français à télécharger.
private struct Accueil: View {
    let modele: ModeleReunion

    var body: some View {
        List {
            Section {
                switch modele.transcription {
                case .inconnue:
                    HStack(spacing: 10) {
                        ProgressView()
                        Text("Vérification de cet iPhone…").foregroundStyle(Jeton.texte2)
                    }
                case .prete:
                    Label("Transcription : oui", systemImage: "checkmark.circle")
                case .aTelecharger:
                    Label("Transcription : oui, après un téléchargement", systemImage: "arrow.down.circle")
                    if let avancement = modele.telechargement {
                        ProgressView(avancement)
                    } else {
                        Button("Télécharger le français") { Task { await modele.telecharger() } }
                    }
                case .impossible(let raison):
                    Label("Transcription : non", systemImage: "xmark.circle")
                    Text(raison).foregroundStyle(Jeton.texte2)
                }
                if let empechement = ResumeReunion.empechement {
                    Label("Résumé : non", systemImage: "xmark.circle")
                    Text(empechement).foregroundStyle(Jeton.texte2)
                } else {
                    Label("Résumé : oui", systemImage: "checkmark.circle")
                }
            } header: {
                EnTete(titre: "Cet iPhone")
            } footer: {
                if modele.transcription == .aTelecharger {
                    Text("iOS télécharge le français chez Apple, une seule fois. C’est la seule chose qui passe par Internet.")
                }
            }
            if modele.microRefuse {
                Section {
                    Text("Survol n’a pas accès au micro.").foregroundStyle(Jeton.texte)
                    if let reglages = URL(string: UIApplication.openSettingsURLString) { Link("Ouvrir les Réglages", destination: reglages) }
                }
            }
            Section {} footer: {
                Text("Le son sert à écrire le texte, puis disparaît : il n’est jamais gardé, ni envoyé. Le texte reste sur cet iPhone jusqu’à « Tout effacer », ou jusqu’à ta déconnexion.")
            }
        }
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .foregroundStyle(Jeton.texte)
    }
}

/// Ce qui coupe ou change le micro, et la mémoire. Le système ne prévient pas toujours sur le fil principal.
private struct Interruptions: ViewModifier {
    let modele: ModeleReunion

    func body(content: Content) -> some View {
        content
            .onReceive(avis(AVAudioSession.interruptionNotification)) { avis in
                // La fin d'un appel ne reprend rien : la personne touche « Reprendre ».
                guard let brut = avis.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt,
                      AVAudioSession.InterruptionType(rawValue: brut) == .began else { return }
                let heure = Horodatage(date: Date()).heure
                Task { await modele.suspendre("Depuis \(heure) : un appel ou une autre app a pris le micro.") }
            }
            .onReceive(avis(.AVAudioEngineConfigurationChange)) { _ in modele.microChange() }
            .onReceive(avis(AVAudioSession.mediaServicesWereResetNotification)) { _ in
                Task { await modele.suspendre("Le son de l’iPhone a redémarré.") }
            }
            .onReceive(avis(UIApplication.didReceiveMemoryWarningNotification)) { _ in modele.memoireBasse() }
    }

    private func avis(_ nom: Notification.Name) -> some Publisher<Notification, Never> {
        NotificationCenter.default.publisher(for: nom).receive(on: DispatchQueue.main)
    }
}
#endif
