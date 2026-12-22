import SurvolKit
import SwiftUI

/// Une conversation : le fil, puis la saisie posée au-dessus du clavier.
struct EcranConversation: View {
    let ouvrirNote: (ResumeNote) -> Void
    let fermer: () -> Void

    @State private var modele: ModeleConversation
    @State private var position = ScrollPosition(idType: String.self, edge: .bottom)
    /// Le bas du fil est à l'écran : ce qui arrive pousse le reste. Plus haut, ce qu'on lit ne bouge pas.
    @State private var enBas = true
    /// Un message est arrivé plus bas que ce qu'on regarde.
    @State private var nouveaux = false
    /// Le message cité qu'on vient de rejoindre.
    @State private var vise: String?
    @State private var fiche = false
    @State private var aSupprimer: Message?
    @State private var aSignaler: CibleSignalement?
    @FocusState private var saisie: Bool
    @Environment(\.scenePhase) private var phase
    @Environment(\.accessibilityReduceMotion) private var sansMouvement

    init(id: Int, messages: ModeleMessages, ouvrirNote: @escaping (ResumeNote) -> Void, fermer: @escaping () -> Void) {
        self.ouvrirNote = ouvrirNote
        self.fermer = fermer
        _modele = State(initialValue: ModeleConversation(id: id, messages: messages))
    }

    private var messages: ModeleMessages { modele.messages }
    private var serveur: URL { messages.session.serveur }
    private var mouvement: Animation? { sansMouvement ? nil : .snappy }

    /// Le nom connu de la liste s'affiche dès la poussée, avant le fil.
    private var titre: String {
        modele.fil?.conversation.title ?? messages.liste.first { $0.id == modele.id }?.title ?? ""
    }

    var body: some View {
        ecran
            .navigationTitle(titre)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if modele.fil != nil {
                    ToolbarItem(placement: .topBarTrailing) {
                        Button("Détails de la conversation", systemImage: "info") { fiche = true }.tint(Jeton.texte)
                    }
                }
            }
            .toolbar(.hidden, for: .tabBar)
            .accessibilityIdentifier("ecran-conversation")
            .sheet(isPresented: $fiche) { FicheConversation(modele: modele) }
            .sheet(item: $aSignaler) { FeuilleSignalement(cible: $0, messages: messages) }
            .confirmationDialog(
                "Supprimer ce message ?",
                isPresented: Binding(get: { aSupprimer != nil }, set: { if !$0 { aSupprimer = nil } }),
                titleVisibility: .visible,
                presenting: aSupprimer
            ) { message in
                Button("Supprimer pour tout le monde", role: .destructive) { Task { await modele.supprimer(message) } }
                Button("Annuler", role: .cancel) {}
            }
            .environment(\.openURL, OpenURLAction { suivre($0) })
    }

    /// À part de `body` : la vie de l'écran et ses retours haptiques.
    private var ecran: some View {
        fil
            .background(Jeton.fond)
            .overlay { etat }
            .overlay(alignment: .bottom) { boutonNouveaux }
            .bandeauHorsLigne(modele.horsLigne)
            .safeAreaBar(edge: .bottom) { bas }
            .sensoryFeedback(.selection, trigger: modele.reactionsPosees)
            .sensoryFeedback(trigger: refuses) { avant, apres in apres > avant ? .error : nil }
            .onAppear {
                messages.ouverte = modele
                modele.montrerLaCopie()
                modele.reprendreLeBrouillon()
                modele.visible = phase == .active
                Task { await modele.charger() }
            }
            .onDisappear {
                modele.visible = false
                modele.ranger()
                if messages.ouverte === modele { messages.ouverte = nil }
            }
            .onChange(of: phase) {
                modele.visible = phase == .active
                modele.marquerLu()
                if phase != .active { messages.ecrireLeFichier() }
            }
            .onChange(of: modele.partie) { if modele.partie { fermer() } }
            // Mes envois et ce qui arrive se suivent à part : un envoi en échec, toujours au bas du fil, ne cache rien.
            .onChange(of: modele.attente.last?.key) { _, envoi in if envoi != nil { descendre() } }
            .onChange(of: modele.fil?.messages.last?.id) { avant, dernier in
                if let avant, let dernier, dernier > avant { arrive() }
            }
    }

    /// Mes envois que le serveur a refusés.
    private var refuses: Int { modele.attente.count { $0.refus != nil } }

    // MARK: Le fil

    private var fil: some View {
        ScrollView {
            LazyVStack(spacing: 0) {
                // La marge dans chaque ligne, pas autour de la pile : `position` collerait les messages au bord de l'écran.
                Group {
                    if let fil = modele.fil {
                        if fil.conversation.more { anciens }
                        lignes(fil)
                    }
                    LigneEcrit(modele: modele)
                }
                .padding(.horizontal)
            }
            .scrollTargetLayout()
            .padding(.vertical, 8)
        }
        .scrollPosition($position)
        .defaultScrollAnchor(.bottom)
        .defaultScrollAnchor(enBas || modele.anciensEnCours ? .bottom : .top, for: .sizeChanges)
        .scrollDismissesKeyboard(.interactively)
        .onScrollGeometryChange(for: Bool.self) { $0.contentSize.height - $0.visibleRect.maxY < 80 } action: { _, bas in
            enBas = bas
            modele.enBas = bas
            if bas {
                withAnimation(mouvement) { nouveaux = false }
                modele.marquerLu()
            }
        }
    }

    private func lignes(_ fil: FilMessages) -> some View {
        let lecture = fil.lecture(de: modele.moi)
        return ForEach(fil.lignes(envois: modele.attente, moi: modele.moi)) { ligne in
            LigneMessage(
                ligne: ligne, moi: modele.moi, groupe: fil.conversation.groupe,
                lecteurs: lecture?.message == ligne.message.id ? lecture?.lecteurs : nil,
                ecriture: fil.conversation.ouverte && !messages.espaces.lectureSeule,
                signalable: !messages.motifs.isEmpty, vise: vise == ligne.id,
                serveur: serveur, faire: faire
            )
            .transition(entree(mien: ligne.message.author?.id == modele.moi))
        }
    }

    /// Mon message monte de la saisie, celui d'un autre du bas du fil.
    private func entree(mien: Bool) -> AnyTransition {
        guard !sansMouvement else { return .opacity }
        return .asymmetric(
            insertion: .offset(y: 44).combined(with: .scale(scale: 0.94, anchor: mien ? .bottomTrailing : .bottomLeading)).combined(with: .opacity),
            removal: .opacity
        )
    }

    /// Les messages d'avant se chargent en remontant.
    private var anciens: some View {
        ProgressView()
            .frame(maxWidth: .infinity, minHeight: 44)
            .accessibilityLabel("Messages plus anciens")
            // Construite aussi à l'ouverture, avant que le fil se pose en bas : là, elle ne demande rien.
            .onAppear { if !enBas { Task { await modele.chargerLesAnciens() } } }
    }

    private func arrive() {
        guard let dernier = modele.fil?.messages.last else { return }
        let mien = dernier.author?.id == modele.moi
        if enBas {
            descendre()
        } else if !mien {
            withAnimation(mouvement) { nouveaux = true }
        }
        if !mien, dernier.event == nil {
            AccessibilityNotification.Announcement("\(dernier.nom) : \(LiensMessage.apercu(dernier.text, serveur: serveur))").post()
        }
    }

    private func descendre() {
        withAnimation(mouvement) { position.scrollTo(edge: .bottom) }
    }

    @ViewBuilder
    private var etat: some View {
        if modele.fil == nil {
            if let erreur = modele.erreur {
                ContentUnavailableView {
                    Label("La conversation ne s’affiche pas", systemImage: "wifi.exclamationmark")
                } description: {
                    Text(erreur.phrase)
                } actions: {
                    Button("Réessayer") { Task { await modele.charger() } }.buttonStyle(.plein)
                }
            } else {
                AttenteDiscrete()
            }
        }
    }

    // MARK: Le bas

    @ViewBuilder
    private var boutonNouveaux: some View {
        if nouveaux {
            Button("Nouveaux messages", systemImage: "arrow.down") { descendre() }
                .buttonStyle(.glass)
                .padding(.bottom, 8)
                .transition(duBas)
        }
    }

    private var duBas: AnyTransition { sansMouvement ? .opacity : .move(edge: .bottom).combined(with: .opacity) }

    @ViewBuilder
    private var bas: some View {
        VStack(spacing: 8) {
            if messages.espaces.lectureSeule {
                note(messages.espaces.moi?.message ?? "Ton compte est en lecture seule.")
            } else if modele.fil?.conversation.state == "blocked" {
                note("Tu as bloqué cette personne : plus de message entre vous.")
                Button("Débloquer") { Task { await modele.debloquer() } }.buttonStyle(.glass)
            } else if modele.fil?.conversation.state == "gone" {
                note("Ce compte est supprimé : la conversation se lit, sans réponse possible.")
            } else if modele.fil?.conversation.ouverte == false {
                // Un état que cette version de l'app ne connaît pas : on ne propose pas d'écrire.
                note("Cette conversation se lit, sans réponse possible.")
            } else {
                // Là dès la poussée : le bas de l'écran ne change pas de hauteur quand le fil arrive.
                BarreSaisie(modele: modele, saisie: $saisie, serveur: serveur).disabled(modele.fil == nil)
            }
        }
        .padding(.horizontal)
        .padding(.vertical, 8)
    }

    private func note(_ texte: String) -> some View {
        Text(texte).font(.footnote).foregroundStyle(Jeton.texte2).multilineTextAlignment(.center).frame(maxWidth: .infinity)
    }

    // MARK: Les gestes

    private func faire(_ action: ActionMessage, _ message: Message) {
        switch action {
        case .repondre:
            modele.repondre(a: message)
            saisie = true
        case .modifier:
            modele.modifier(message)
            saisie = true
        case .supprimer:
            aSupprimer = message
        case .signaler:
            aSignaler = CibleSignalement(.message, message.id)
        case .reagir(let emoji):
            Task { await modele.reagir(message, emoji) }
        case .viser(let id):
            guard let cible = modele.fil?.messages.first(where: { $0.id == id })?.ligne else {
                messages.avis = Avis(texte: "Ce message est plus ancien : remonte dans la conversation.")
                return
            }
            withAnimation(mouvement) {
                position.scrollTo(id: cible, anchor: .center)
                vise = cible
            }
            Task {
                try? await Task.sleep(for: .seconds(1.2))
                if vise == cible { withAnimation(.smooth) { vise = nil } }
            }
        case .renvoyer(let envoi): messages.renvoyer(envoi)
        case .renoncer(let envoi): withAnimation(mouvement) { messages.renoncer(envoi) }
        case .reprendre(let envoi):
            modele.reprendre(envoi)
            saisie = true
        }
    }

    /// Le filtre des notes : hors de lui, rien ne s'ouvre.
    private func suivre(_ adresse: URL) -> OpenURLAction.Result {
        // Un fichier de Survol va dans Safari.
        guard case .note(let id)? = LienNote(adresse, serveur: serveur) else {
            return LienNote(adresse, serveur: serveur) == nil ? .discarded : .systemAction
        }
        Task { if let note = await modele.ouvrirNote(id) { ouvrirNote(note) } }
        return .handled
    }
}

extension Message {
    var nom: String { author?.name ?? "Compte supprimé" }
}

// MARK: La saisie

private struct BarreSaisie: View {
    @Bindable var modele: ModeleConversation
    var saisie: FocusState<Bool>.Binding
    let serveur: URL

    private let forme = RoundedRectangle(cornerRadius: 22)

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let preparation {
                HStack {
                    Text(preparation).font(.footnote).foregroundStyle(Jeton.texte2).lineLimit(2)
                    Spacer(minLength: 8)
                    Button("Annuler", systemImage: "xmark") { modele.annulerLaPreparation() }
                        .labelStyle(.iconOnly)
                        .foregroundStyle(Jeton.texte2)
                        .frame(minWidth: 44, minHeight: 44)
                }
                .padding(.leading, 16)
                .modifier(VerreLisible(forme: forme))
            }
            HStack(alignment: .bottom, spacing: 8) {
                TextField("Ton message", text: $modele.texte, axis: .vertical)
                    .lineLimit(1...6)
                    .focused(saisie)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 11)
                    .frame(minHeight: 44)
                    .modifier(VerreLisible(forme: forme))
                Button(modele.modifie == nil ? "Envoyer" : "Enregistrer", systemImage: modele.modifie == nil ? "paperplane.fill" : "checkmark") {
                    Task { await modele.envoyer() }
                }
                .labelStyle(.iconOnly)
                .frame(minWidth: 44, minHeight: 44)
                .foregroundStyle(modele.peutEnvoyer ? Jeton.accentTexte : Jeton.texte2)
                .background(modele.peutEnvoyer ? AnyShapeStyle(.tint) : AnyShapeStyle(Jeton.carte), in: .circle)
                .contentShape(.circle)
                .disabled(!modele.peutEnvoyer)
                .animation(.snappy, value: modele.peutEnvoyer)
            }
        }
    }

    private var preparation: String? {
        if modele.modifie != nil { return "Modifier ton message" }
        return modele.reponse.map { "Réponse à \($0.name) : \(LiensMessage.apercu($0.text, serveur: serveur))" }
    }
}

/// Qui écrit, au bas du fil. À part : lui seul se redessine à chaque « écrit… ».
private struct LigneEcrit: View {
    let modele: ModeleConversation

    private var texte: String? {
        guard let premier = modele.ecrivent.values.first else { return nil }
        return modele.ecrivent.count > 1 ? "Plusieurs personnes écrivent…" : "\(premier) écrit…"
    }

    var body: some View {
        if let texte {
            HStack(spacing: 8) {
                Image(systemName: "ellipsis")
                    .symbolEffect(.variableColor.iterative)
                    .padding(.horizontal, 14)
                    .padding(.vertical, 12)
                    .background(Jeton.carte, in: .capsule)
                    .accessibilityHidden(true)
                Text(texte).font(.footnote)
            }
            .foregroundStyle(Jeton.texte2)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.top, 8)
            .transition(.opacity)
        }
    }
}
