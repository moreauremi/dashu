import SurvolKit
import SwiftUI

extension View {
    /// Le canal en direct suit l'app : ouvert quand elle est à l'écran et que le compte est connu, fermé en arrière-plan.
    func messagesEnDirect(_ modele: ModeleMessages) -> some View { modifier(MessagesEnDirect(modele: modele)) }
}

private struct MessagesEnDirect: ViewModifier {
    let modele: ModeleMessages
    @Environment(\.scenePhase) private var phase

    private struct Vie: Equatable {
        let reveils: Int
        let ouverte: Bool
        /// `nil` : pas encore connu.
        let compte: Int?
        /// Accepter ouvre le canal ; le retrait, fait dans Réglages, relit la liste.
        let accepte: Bool
        let retraits: Int
    }

    func body(content: Content) -> some View {
        let vie = Vie(
            reveils: modele.session.reveils, ouverte: phase != .background, compte: modele.espaces.moi?.id,
            accepte: modele.accord == nil, retraits: modele.espaces.retraitsDAccord
        )
        content.task(id: vie) {
            guard vie.ouverte else { return }
            // Au premier lancement, SwiftUI ne redessine pas toujours ici quand le compte arrive : on le demande.
            if vie.compte == nil { await modele.espaces.charger() }
            if let compte = modele.espaces.moi?.id, !Task.isCancelled { await modele.vivre(compte) }
        }
    }
}

/// Les invitations, puis les conversations, la plus récente d'abord.
struct EcranMessages: View {
    @Bindable var modele: ModeleMessages

    private enum Etape: Hashable {
        case conversation(Int)
        case note(ResumeNote)
        case signalements
    }

    @State private var chemin: [Etape] = []
    @State private var recherche = ""
    @State private var cherche = false
    @State private var nouvelle = false
    /// Pour les notes ouvertes depuis un message.
    @State private var notes: ModeleNotes

    init(modele: ModeleMessages) {
        self.modele = modele
        _notes = State(initialValue: ModeleNotes(session: modele.session, espaces: modele.espaces))
    }

    var body: some View {
        NavigationStack(path: $chemin) {
            racine
                .navigationTitle("Messages")
                .toolbar { ToolbarItem(placement: .topBarTrailing) { reglages } }
                .navigationDestination(for: Etape.self) { etape in
                    switch etape {
                    case .conversation(let id):
                        EcranConversation(id: id, messages: modele) { chemin.append(.note($0)) } fermer: { chemin = [] }
                    case .note(let note):
                        NoteOuverte(resume: note, modele: notes, espaces: modele.espaces, reveils: modele.session.reveils)
                    case .signalements:
                        EcranSignalements(messages: modele)
                    }
                }
        }
        .overlay(alignment: .bottom) { VueAvis(avis: $modele.avis).padding(.bottom, chemin.isEmpty ? 0 : 64) }
        .sheet(isPresented: $nouvelle) {
            FeuilleNouvelleConversation(modele: modele) { chemin = [.conversation($0)] }
        }
        .onChange(of: modele.accord == nil) { _, ouverte in
            if !ouverte { (chemin, nouvelle) = ([], false) }
        }
        .task(id: modele.session.reveils) {
            await modele.chargerReglages()
            await modele.chargerLesMotifs()
        }
    }

    @ViewBuilder
    private var racine: some View {
        if let accord = modele.accord { VueAccord(accord: accord, modele: modele) } else { liste }
    }

    private var liste: some View {
        List {
            if modele.charge, modele.erreur == nil {
                ForEach(0..<3, id: \.self) { rang in
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Une personne")
                        Text("Un message en cours d’arrivée").font(.subheadline)
                    }
                    .padding(.vertical, 8)
                    .redacted(reason: .placeholder)
                    .modifier(ApresUnDelai(millisecondes: 150))
                    .accessibilityLabel("Chargement")
                    .listRowBackground(Jeton.carte)
                    // Comme dans l'Accueil (`Fantomes`) : ouverte depuis Plus, la liste garderait un trou à leur place.
                    .id("fantome-\(rang)")
                }
            }
            if recherche.isEmpty, let demandes = modele.demandes {
                if let question = demandes.question, !modele.espaces.lectureSeule {
                    SectionQuestionDemandes(question: question, modele: modele)
                }
                if !demandes.received.isEmpty {
                    Section {
                        ForEach(demandes.received) { demande in
                            LigneDemande(demande: demande, modele: modele) { chemin = [.conversation($0)] }
                        }
                    } header: {
                        EnTete(titre: "Demandes")
                    } footer: {
                        Text("Si tu refuses, cette personne n’en est pas prévenue.").foregroundStyle(Jeton.texte2)
                    }
                }
            }
            let invitations = trouvees(modele.invitations)
            if !invitations.isEmpty {
                Section(entete: "Invitations") {
                    ForEach(invitations) { LigneInvitation(invitation: $0, modele: modele) }
                }
            }
            let conversations = trouvees(modele.conversations)
            if !conversations.isEmpty {
                Section {
                    ForEach(conversations) { conversation in
                        NavigationLink(value: Etape.conversation(conversation.id)) {
                            LigneConversation(conversation: conversation, serveur: modele.session.serveur)
                        }
                    }
                }
            }
            if recherche.isEmpty, let envoyees = modele.demandes?.sent, !envoyees.isEmpty {
                Section(entete: "Demandes envoyées") {
                    ForEach(envoyees) { demande in
                        LabeledContent("@\(demande.username)", value: Date(timeIntervalSince1970: Double(demande.at)).formatted(date: .abbreviated, time: .omitted))
                            .foregroundStyle(Jeton.texte)
                            .listRowBackground(Jeton.carte)
                    }
                }
            }
        }
        .accessibilityIdentifier("ecran-messages")
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(Jeton.fond)
        .contentMargins(.bottom, 88, for: .scrollContent)
        .refreshable { await modele.charger() }
        .loupe($recherche, ouverte: $cherche, invite: "Rechercher une conversation")
        .overlay { vide }
        .bandeauHorsLigne(modele.horsLigne)
        .overlay(alignment: .bottomTrailing) {
            if !modele.espaces.lectureSeule {
                BoutonPlus(titre: "Nouvelle conversation") { nouvelle = true }.padding()
            }
        }
    }

    private func trouvees(_ liste: [ResumeConversation]) -> [ResumeConversation] {
        let mots = Recherche.mots(recherche)
        return mots.isEmpty ? liste : liste.filter { Recherche.correspond(mots, [$0.title, $0.preview, $0.from ?? ""]) }
    }

    @ViewBuilder
    private var reglages: some View {
        let montre = modele.espaces.lectureSeule || modele.accord != nil ? nil : modele.luMontre
        let demandes = modele.espaces.lectureSeule ? nil : modele.demandes
        if montre != nil || demandes != nil || !modele.motifs.isEmpty {
            Menu("Réglages des messages", systemImage: "ellipsis") {
                if let montre {
                    Section("Coupé, tu ne vois plus non plus quand les autres ont lu.") {
                        Toggle("Dire quand j’ai lu", isOn: Binding(get: { montre }, set: { oui in Task { await modele.montrerLu(oui) } }))
                    }
                }
                if let demandes {
                    Section("Quelqu’un qui connaît ton @nom exact peut demander à t’écrire.") {
                        Toggle("Recevoir des demandes", isOn: Binding(
                            get: { demandes.enabled }, set: { oui in Task { await modele.recevoirDesDemandes(oui) } }
                        ))
                    }
                }
                if !modele.motifs.isEmpty {
                    Button("Signalements et blocages", systemImage: "hand.raised") { chemin = [.signalements] }
                }
            }
            .tint(Jeton.texte)
        }
    }

    /// Ni question, ni demande : la place est libre pour dire qu'il n'y a rien.
    private var demandesVides: Bool {
        modele.demandes.map { $0.question == nil && $0.received.isEmpty && $0.sent.isEmpty } ?? true
    }

    @ViewBuilder
    private var vide: some View {
        if let erreur = modele.erreur, modele.charge {
            EchecDEcran(titre: "Tes messages ne s’affichent pas", erreur: erreur) { await modele.charger() }
        } else if !modele.charge, modele.liste.isEmpty, demandesVides {
            ContentUnavailableView(
                "Aucun message",
                systemImage: Onglet.messages.symbole,
                description: Text(modele.demandes == nil
                    ? "Écris à quelqu’un \(modele.portee), ou crée un groupe."
                    : "Écris à quelqu’un \(modele.portee), ou demande à écrire à une personne avec son @nom exact.")
            )
        } else if !recherche.isEmpty, trouvees(modele.liste).isEmpty {
            AucunResultat(texte: recherche)
        }
    }
}

private struct LigneConversation: View {
    let conversation: ResumeConversation
    let serveur: URL

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            PastillePersonne(initiales: conversation.initiales)
            VStack(alignment: .leading, spacing: 2) {
                ViewThatFits(in: .horizontal) {
                    HStack(alignment: .firstTextBaseline) {
                        titre.lineLimit(1)
                        Spacer(minLength: 8)
                        quand
                    }
                    VStack(alignment: .leading) {
                        titre
                        quand
                    }
                }
                HStack(alignment: .top) {
                    if conversation.muted {
                        Image(systemName: "bell.slash").imageScale(.small).accessibilityLabel("Silencieuse")
                    }
                    Text(apercu).lineLimit(2)
                    Spacer(minLength: 8)
                    if conversation.unread > 0 {
                        Text("\(conversation.unread)")
                            .font(.footnote.weight(.semibold))
                            .monospacedDigit()
                            .contentTransition(.numericText())
                            .foregroundStyle(Jeton.accentTexte)
                            .padding(.horizontal, 7)
                            .padding(.vertical, 2)
                            .background(.tint, in: .capsule)
                            .accessibilityLabel("\(conversation.unread) à lire")
                            .transition(.scale.combined(with: .opacity))
                    }
                }
                .font(.subheadline)
                .foregroundStyle(Jeton.texte2)
            }
            // Le filet part du nom : seul, le système le cale sur les initiales.
            .alignmentGuide(.listRowSeparatorLeading) { $0[.leading] }
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .combine)
        .listRowBackground(Jeton.carte)
    }

    private var titre: some View {
        Text(conversation.title).font(.headline).fontWeight(conversation.unread > 0 ? .bold : .medium).foregroundStyle(Jeton.texte)
    }

    private var quand: some View {
        let horodatage = conversation.horodatage
        let aujourdhui = Paris.jour(Date())
        return Text(horodatage.jour == aujourdhui ? horodatage.heure.description : horodatage.jour.relatif(a: aujourdhui))
            .font(.footnote)
            .monospacedDigit()
            .foregroundStyle(Jeton.texte2)
    }

    private var apercu: String {
        guard !conversation.preview.isEmpty else { return "Aucun message" }
        let texte = LiensMessage.apercu(conversation.preview, serveur: serveur)
        if conversation.from_me { return "Toi : \(texte)" }
        return conversation.groupe ? "\(conversation.from ?? "Compte supprimé") : \(texte)" : texte
    }
}

private struct LigneInvitation: View {
    let invitation: ResumeConversation
    let modele: ModeleMessages
    @State private var enCours = false

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 12) {
                PastillePersonne(initiales: invitation.initiales)
                VStack(alignment: .leading, spacing: 2) {
                    Text(invitation.title).font(.headline).foregroundStyle(Jeton.texte)
                    Text("\(invitation.from ?? "Quelqu’un") t’invite dans ce groupe").font(.subheadline).foregroundStyle(Jeton.texte2)
                }
            }
            .accessibilityElement(children: .combine)
            if !modele.espaces.lectureSeule {
                ViewThatFits(in: .horizontal) {
                    HStack { boutons }
                    VStack(alignment: .leading) { boutons }
                }
                .disabled(enCours)
            }
        }
        .padding(.vertical, 4)
        .listRowBackground(Jeton.carte)
    }

    @ViewBuilder
    private var boutons: some View {
        // Un style explicite : sinon toute la ligne est un seul bouton.
        Button("Accepter") { repondre(true) }
            .buttonStyle(.borderedProminent)
            .foregroundStyle(Jeton.accentTexte)
            .accessibilityLabel("Accepter l’invitation dans \(invitation.title)")
        Button("Refuser") { repondre(false) }
            .buttonStyle(.bordered)
            .accessibilityLabel("Refuser l’invitation dans \(invitation.title)")
    }

    private func repondre(_ accepter: Bool) {
        enCours = true
        Task {
            await modele.repondre(invitation.id, accepter: accepter)
            enCours = false
        }
    }
}

/// Les initiales de quelqu'un, dans sa couleur ; neutre pour un groupe. Décoratif : le nom est écrit à côté.
struct PastillePersonne: View {
    let initiales: String
    var couleur = ""
    @ScaledMetric private var taille: CGFloat

    init(initiales: String, couleur: String = "", taille: CGFloat = 40) {
        self.initiales = initiales
        self.couleur = couleur
        _taille = ScaledMetric(wrappedValue: taille, relativeTo: .subheadline)
    }

    var body: some View {
        Text(initiales.isEmpty ? "?" : initiales)
            .font(.subheadline.weight(.semibold))
            .minimumScaleFactor(0.5)
            .lineLimit(1)
            .foregroundStyle(CouleurEspace(cle: couleur, usage: .texte))
            .frame(width: taille, height: taille)
            .background(CouleurEspace(cle: couleur, usage: .bloc), in: .circle)
            .accessibilityHidden(true)
    }
}

/// Une personne ou plusieurs : à partir de deux, c'est un groupe, et il lui faut un nom.
private struct FeuilleNouvelleConversation: View {
    let modele: ModeleMessages
    let ouvrir: (Int) -> Void

    @State private var mots = ""
    @State private var gens: [Personne] = []
    @State private var choisis: [Personne] = []
    @State private var titre = ""
    @State private var charge = true
    @State private var envoi = false
    @State private var erreur: String?
    /// Une demande vient de partir : à qui.
    @State private var demandee: String?
    @Environment(\.dismiss) private var fermer

    var body: some View {
        NavigationStack {
            List {
                // La phrase est là avant la saisie : sinon, rien ne dirait qu'un @nom suffit.
                if modele.demandes != nil, choisis.isEmpty, mots.isEmpty || demandable != nil {
                    Section {
                        if let demandable {
                            Button("Envoyer une demande à @\(demandable)", systemImage: "paperplane") { demander(demandable) }.disabled(envoi)
                        }
                    } footer: {
                        Text("Pour écrire à une personne sans partager d’espace avec elle, tape son @nom exact.").foregroundStyle(Jeton.texte2)
                    }
                    .listRowBackground(Jeton.carteFeuille)
                }
                if choisis.count > 1 {
                    Section {
                        TextField("Nom du groupe", text: $titre)
                    } footer: {
                        Text("Chaque personne reçoit une invitation, à accepter ou à refuser.").foregroundStyle(Jeton.texte2)
                    }
                    .listRowBackground(Jeton.carteFeuille)
                }
                Section {
                    // Les personnes choisies restent en tête, même hors de la recherche.
                    ForEach(choisis + gens.filter { personne in !choisis.contains { $0.id == personne.id } }) { ligne($0) }
                } footer: {
                    if let erreur { Text(erreur).foregroundStyle(Jeton.danger) }
                }
                .listRowBackground(Jeton.carteFeuille)
            }
            .fondDeFeuille()
            .overlay {
                if charge {
                    ProgressView()
                } else if gens.isEmpty, choisis.isEmpty, demandable == nil, erreur == nil {
                    // Sans rien chercher, une liste vide dit pourquoi ; avec un nom, qu'il n'y est pas.
                    if mots.isEmpty {
                        ContentUnavailableView(
                            "Personne pour l’instant", systemImage: "person.2",
                            description: Text("Tu peux écrire à quelqu’un \(modele.portee).")
                        )
                    } else {
                        ContentUnavailableView("Personne à ce nom", systemImage: "person.2")
                    }
                }
            }
            .searchable(text: $mots, placement: .navigationBarDrawer(displayMode: .always), prompt: "Prénom, nom ou @nom")
            .navigationTitle("Nouvelle conversation")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(role: .close) { fermer() }.tint(Jeton.texte)
                }
                ToolbarItem(placement: .confirmationAction) {
                    if envoi {
                        ProgressView().accessibilityLabel("Ouverture en cours")
                    } else {
                        Button(choisis.count > 1 ? "Créer" : "Écrire", action: commencer).buttonStyle(.plein).disabled(!pret)
                    }
                }
            }
            .task(id: mots) { await chercher() }
            .alert("Demande envoyée", isPresented: Binding(get: { demandee != nil }, set: { if !$0 { demandee = nil } })) {
                Button("OK") { fermer() }
            } message: {
                Text(modele.demandes?.note ?? "")
            }
        }
        .interactiveDismissDisabled(envoi)
    }

    /// Le `@nom` tapé, qu'il existe ou non : l'app ne le propose ni ne le complète.
    private var demandable: String? { modele.demandes == nil || !choisis.isEmpty ? nil : DemandesMessages.nom(mots) }

    private func demander(_ nom: String) {
        guard !envoi else { return }
        envoi = true
        erreur = nil
        Task {
            do {
                if let conversation = try await modele.demander(nom) {
                    fermer()
                    ouvrir(conversation)
                } else {
                    demandee = nom
                }
            } catch {
                dire(error)
            }
            envoi = false
        }
    }

    private var nom: String { titre.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var pret: Bool { choisis.count == 1 || (choisis.count > 1 && !nom.isEmpty) }

    private func ligne(_ personne: Personne) -> some View {
        let choisie = choisis.contains { $0.id == personne.id }
        return Button {
            if choisie { choisis.removeAll { $0.id == personne.id } } else { choisis.append(personne) }
        } label: {
            HStack(spacing: 12) {
                PastillePersonne(initiales: personne.initials, couleur: personne.color)
                Text(personne.name).foregroundStyle(Jeton.texte)
                Spacer()
                Image(systemName: choisie ? "checkmark.circle.fill" : "circle")
                    .foregroundStyle(choisie ? AnyShapeStyle(.tint) : AnyShapeStyle(Jeton.texte3))
                    .accessibilityHidden(true)
            }
            .contentShape(.rect)
        }
        .accessibilityAddTraits(choisie ? .isSelected : [])
    }

    private func chercher() async {
        // Une demande par pause dans la frappe, pas par lettre.
        try? await Task.sleep(for: .milliseconds(mots.isEmpty ? 0 : 250))
        guard !Task.isCancelled else { return }
        do {
            gens = try await modele.personnes(mots)
            erreur = nil
        } catch is CancellationError {
            return
        } catch {
            dire(error)
        }
        charge = false
    }

    private func commencer() {
        guard pret, !envoi else { return }
        envoi = true
        Task {
            do {
                let id = try await modele.commencer(avec: choisis.map(\.id), titre: nom)
                fermer()
                ouvrir(id)
            } catch {
                dire(error)
            }
            envoi = false
        }
    }

    private func dire(_ erreur: any Error) {
        modele.session.noter(erreur)
        self.erreur = (erreur as? ErreurSurvol)?.phrase ?? "Ça n’a pas marché. Réessaie."
    }
}
