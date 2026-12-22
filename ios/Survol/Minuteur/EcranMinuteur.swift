import SurvolKit
import SwiftUI

/// Le minuteur : choisir une durée et démarrer, puis le grand compteur et ses gestes.
struct EcranMinuteur: View {
    let session: Session
    let espaces: EspaceActif

    @State private var modele: ModeleMinuteur
    @State private var minutes = 25
    @State private var pause = 5
    @State private var tache: Int?
    @State private var arreter = false
    @ScaledMetric(relativeTo: .largeTitle) private var corps: CGFloat = 72
    @Environment(\.accessibilityReduceMotion) private var calme
    @Environment(\.teinte) private var teinte

    init(session: Session, espaces: EspaceActif) {
        self.session = session
        self.espaces = espaces
        _modele = State(initialValue: ModeleMinuteur(session: session, espaces: espaces))
    }

    var body: some View {
        NavigationStack {
            Group {
                switch modele.chargement {
                case .premier: AttenteDiscrete()
                case .echec(let erreur): echec(erreur)
                case .pret:
                    if let compteur = modele.compteur {
                        // Les secondes tombent avec celles du serveur.
                        TimelineView(.periodic(from: compteur.recue, by: 1)) { instant in
                            if let vue = compteur.vue(a: instant.date) {
                                enCours(compteur.seance, vue)
                            } else {
                                depart
                            }
                        }
                    } else {
                        depart
                    }
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Jeton.fond)
            .bandeauHorsLigne(modele.horsLigne)
            .navigationTitle("Minuteur")
            .choixEspace(espaces)
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("ecran-minuteur")
        .overlay(alignment: .bottom) { VueAvis(avis: $modele.avis) }
        .confirmationDialog("Arrêter la séance ?", isPresented: $arreter, titleVisibility: .visible) {
            Button("Arrêter", role: .destructive) { modele.faire(.stop) }
            Button("Continuer", role: .cancel) {}
        } message: {
            Text("Le temps déjà fait est gardé, à partir d’une minute.")
        }
        .onAppear { modele.montrerLaCopie() }
        .task(id: session.reveils) { await modele.charger() }
        .task(id: espaces.slug) {
            await modele.chargerLesTaches()
            if !modele.taches.contains(where: { $0.id == tache }) { tache = nil }
        }
        // À la fin d'une phase, le serveur dit la suite ; sans réseau, le compteur la calcule seul.
        .task(id: modele.compteur) {
            guard let fin = modele.compteur?.finDePhase else { return }
            try? await Task.sleep(for: .seconds(max(0, fin.timeIntervalSinceNow) + 1))
            if !Task.isCancelled { await modele.charger() }
        }
    }

    // MARK: Le départ

    private var depart: some View {
        Form {
            Section(entete: "Travail") {
                Picker("Minutes de travail", selection: $minutes) {
                    ForEach(1...180, id: \.self) { Text("\($0) min").tag($0) }
                }
                .pickerStyle(.wheel)
            }
            Section {
                Picker("Pause", selection: $pause) {
                    ForEach(1...30, id: \.self) { Text("\($0) min").tag($0) }
                }
                Picker("Tâche", selection: $tache) {
                    Text("Sans tâche").tag(Int?.none)
                    ForEach(modele.taches) { Text($0.title).tag(Int?.some($0.id)) }
                }
                .pickerStyle(.navigationLink)
            }
            Section {
                Button {
                    Task { await modele.demarrer(tache: tache, minutes: minutes, pause: pause) }
                } label: {
                    Text("Démarrer").fontWeight(.semibold).frame(maxWidth: .infinity, minHeight: 32)
                }
                .buttonStyle(.plein)
                .disabled(espaces.lectureSeule)
                .listRowInsets(EdgeInsets())
                .listRowBackground(Color.clear)
            } footer: {
                Text(espaces.lectureSeule
                    ? espaces.moi?.message ?? "Ton compte est en lecture seule."
                    : "Ce temps n’est visible que par toi. À la fin, ton iPhone te prévient, même verrouillé.")
            }
        }
        .scrollContentBackground(.hidden)
    }

    // MARK: La séance

    private func enCours(_ seance: SeanceMinuteur, _ vue: Compteur.Vue) -> some View {
        ScrollView {
            VStack(spacing: 24) {
                Text(titre(seance, vue.phase))
                    .font(.title3.weight(.semibold))
                    .foregroundStyle(Jeton.texte)
                    .multilineTextAlignment(.center)
                cadran(vue)
                if vue.phase == .pause, seance.task_id != nil, modele.faite != seance.id {
                    grand("C’est fait, cocher la tâche", .done, principal: true)
                }
                actions(vue.phase)
                if modele.notificationsRefusees, vue.phase == .work {
                    Text("Les notifications de Survol sont coupées sur cet iPhone : rien ne sonnera à la fin.")
                        .font(.footnote)
                        .foregroundStyle(Jeton.texte2)
                        .multilineTextAlignment(.center)
                }
            }
            .frame(maxWidth: 420)
            .padding()
            .frame(maxWidth: .infinity)
            // Du travail à la pause : le titre, la couleur et les boutons changent d'un même mouvement.
            .animation(calme ? .default : .smooth(duration: 0.5), value: vue.phase)
        }
        .sensoryFeedback(.success, trigger: vue.phase) { avant, apres in avant == .work && apres == .pause }
    }

    private func titre(_ seance: SeanceMinuteur, _ phase: PhaseMinuteur) -> String {
        switch phase {
        case .pause: "Séance terminée. Souffle un peu."
        case .paused: "En pause"
        case .work: seance.title.isEmpty ? "Séance en cours" : seance.title
        }
    }

    private func cadran(_ vue: Compteur.Vue) -> some View {
        ZStack {
            Circle().stroke(Jeton.separateur, lineWidth: 10)
            Circle()
                .trim(from: 0, to: vue.anneau)
                .stroke(vue.phase == .pause ? Jeton.succes : teinte, style: StrokeStyle(lineWidth: 10, lineCap: .round))
                .rotationEffect(.degrees(-90))
                .animation(calme ? nil : .linear(duration: 1), value: vue.anneau)
            Text(vue.texte)
                .font(.system(size: corps, weight: .light))
                .monospacedDigit()
                .contentTransition(.numericText(countsDown: true))
                .animation(calme ? nil : .snappy, value: vue.reste)
                .lineLimit(1)
                .minimumScaleFactor(0.4)
                .foregroundStyle(vue.phase == .paused ? Jeton.texte2 : Jeton.texte)
                .padding(32)
        }
        .frame(maxWidth: 320)
        .aspectRatio(1, contentMode: .fit)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Temps restant")
        .accessibilityValue(Duration.seconds(vue.reste).formatted(.units(allowed: [.hours, .minutes, .seconds], width: .wide)))
        .accessibilityAddTraits(.updatesFrequently)
        .accessibilityIdentifier("compteur")
    }

    @ViewBuilder
    private func actions(_ phase: PhaseMinuteur) -> some View {
        switch phase {
        case .work:
            grand("Pause", .pause, principal: true)
            grand("+ 5 min", .extend)
        case .paused:
            grand("Reprendre", .resume, principal: true)
            grand("+ 5 min", .extend)
        case .pause:
            grand("Encore 5 min de travail", .extend)
            grand("Passer la pause", .stop)
        }
        if phase != .pause {
            Button("Arrêter", role: .destructive) { arreter = true }
                .foregroundStyle(Jeton.danger)
                .frame(minHeight: 44)
                .disabled(espaces.lectureSeule)
        }
    }
    @ViewBuilder
    private func grand(_ titre: String, _ geste: GesteMinuteur, principal: Bool = false) -> some View {
        let bouton = Button { modele.faire(geste) } label: {
            Text(titre).font(.headline).frame(maxWidth: .infinity, minHeight: 40)
        }
        .disabled(espaces.lectureSeule)
        if principal { bouton.buttonStyle(.plein) } else { bouton.buttonStyle(.glass) }
    }

    private func echec(_ erreur: ErreurSurvol) -> some View {
        ContentUnavailableView {
            Label("Le minuteur ne s’affiche pas", systemImage: "wifi.exclamationmark")
        } description: {
            Text(erreur.phraseDEcran)
        } actions: {
            Button("Réessayer") { Task { await modele.charger() } }.buttonStyle(.plein)
        }
    }
}
