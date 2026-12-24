import SurvolKit
import SwiftUI
import WebKit

/// Un tableau en plein écran. Présenté par-dessus, pas poussé : iOS n'y a aucun geste de retour, le doigt ne fait que dessiner.
struct EcranTableau: View {
    @Bindable var modele: ModeleTableaux
    let tableau: Tableau

    @State private var page: PageTableau
    @State private var taches: ModeleTaches
    @State private var titre: String
    @State private var erreur: ErreurSurvol?
    @State private var fermeture = false
    /// Tout n'est pas au serveur : fermer perdrait ces traits.
    @State private var perte = false
    @Environment(\.scenePhase) private var phase
    @Environment(\.openURL) private var ouvrirAdresse

    init(modele: ModeleTableaux, tableau: Tableau) {
        self.modele = modele
        self.tableau = tableau
        _page = State(initialValue: PageTableau(tableau: tableau.id, client: modele.session.client, serveur: modele.session.serveur))
        _taches = State(initialValue: ModeleTaches(session: modele.session, espaces: modele.espaces))
        _titre = State(initialValue: tableau.title)
    }

    private var lectureSeule: Bool { modele.espaces.lectureSeule || page.etat == .lectureSeule }
    private var peutDessiner: Bool { page.phase == .prete && !page.fige && !lectureSeule }

    var body: some View {
        NavigationStack {
            ZStack {
                Jeton.fond.ignoresSafeArea()
                VueDuTableau(page: page)
                    .opacity(page.phase == .prete ? 1 : 0)
                    // La page garde le texte au-dessus du clavier : l'app ne pousse rien.
                    .ignoresSafeArea(.keyboard)
                    .ignoresSafeArea(.container, edges: .bottom)
                if let erreur {
                    indisponible(erreur)
                } else if page.phase != .prete {
                    AttenteDiscrete()
                }
            }
            .animation(.easeOut(duration: 0.12), value: page.phase)
            .overlay(alignment: .top) { bandeau }
            .overlay(alignment: .topTrailing) { presents }
            .animation(.smooth, value: page.etat)
            .overlay(alignment: .bottom) { VueAvis(avis: $modele.avis) }
            .navigationBarTitleDisplayMode(.inline)
            .modifier(TitreModifiable(titre: $titre, modifiable: !lectureSeule))
            .toolbar { outils }
        }
        // Un trait qui part du bord reste un trait : le geste d'iOS attend un second essai.
        .defersSystemGestures(on: .all)
        .accessibilityIdentifier("ecran-tableau")
        .task {
            ecouter()
            await page.ouvrir()
        }
        .onDisappear { page.fermer() }
        .onChange(of: titre) { _, voulu in
            Task {
                await modele.renommer(tableau.id, voulu)
                // Refusé, ou vide : la barre reprend le vrai titre.
                if let vrai = modele.tableaux.first(where: { $0.id == tableau.id })?.title { titre = vrai }
            }
        }
        .onChange(of: phase) { _, phase in if phase != .active { page.enregistrerEnQuittant() } }
        // Déconnecté, ou un autre compte : la page s'arrête et s'en va avec l'écran.
        .onChange(of: modele.session.etat) {
            page.fermer()
            modele.ouvert = nil
        }
        .onChange(of: page.pairs) { avant, apres in annoncer(avant, apres) }
        .confirmationDialog("Tes derniers traits ne sont pas encore enregistrés", isPresented: $perte, titleVisibility: .visible) {
            Button("Fermer et les perdre", role: .destructive) { modele.ouvert = nil }
            Button("Rester", role: .cancel) {}
        } message: {
            Text("Ils partiront dès que Survol répondra, si tu gardes ce tableau ouvert. Tout le reste est enregistré.")
        }
    }

    // MARK: La page

    /// Jamais `self` dans ces closures : il porte la page, qui se garderait en vie elle-même, avec sa session et son direct,
    /// après la fermeture ou la déconnexion.
    private func ecouter() {
        let (titre, erreur, modele, id, ouvrirAdresse) = ($titre, $erreur, self.modele, tableau.id, self.ouvrirAdresse)
        page.recevoir = { message in
            switch message {
            case .titre(let donne):
                titre.wrappedValue = donne
                modele.poser(donne, sur: id)
            case .lien(let adresse):
                // La règle des notes : une autorisation de Survol ne s'ouvre jamais depuis le dessin d'un camarade.
                if LienNote(adresse, serveur: modele.session.serveur) != nil {
                    ouvrirAdresse(adresse)
                } else {
                    modele.avis = Avis(texte: "Ce lien ne s’ouvre pas depuis un tableau.", sorte: .echec)
                }
            case .message(let texte):
                modele.avis = Avis(texte: texte, sorte: .echec)
            default:
                break
            }
        }
        page.echouer = { echec in
            modele.session.noter(echec)
            let echec = (echec as? ErreurSurvol) ?? .illisible
            switch echec {
            case .refus(code: 403, message: _): modele.disparu(id)
            case .refus(code: 404, message: _) where !echec.routeInconnue: modele.disparu(id)
            default: erreur.wrappedValue = echec
            }
        }
    }

    private func fermer() async {
        guard page.phase == .prete, !lectureSeule else {
            if page.aPerdre { perte = true } else { modele.ouvert = nil }
            return
        }
        fermeture = true
        let enregistre = await page.terminer()
        fermeture = false
        if enregistre { modele.ouvert = nil } else { perte = true }
    }

    /// Le texte choisi devient une tâche pour aujourd'hui, comme l'ajout rapide ; elle part même sans réseau.
    private func enTache() {
        let titre = page.selection.split(whereSeparator: \.isNewline).joined(separator: " ").trimmingCharacters(in: .whitespaces)
        guard !titre.isEmpty else { return }
        let gardee = taches.ajouter(NouvelleTache(title: String(titre.prefix(200)), space: tableau.space, due_date: Paris.jour(Date())))
        modele.avis = gardee ? Avis(texte: "Tâche ajoutée pour aujourd’hui") : Avis(texte: "La tâche n’a pas pu être ajoutée. Réessaie dans un instant.", sorte: .echec)
    }

    // MARK: Les morceaux

    @ToolbarContentBuilder
    private var outils: some ToolbarContent {
        ToolbarItem(placement: .cancellationAction) {
            if fermeture {
                ProgressView().accessibilityLabel("Enregistrement en cours")
            } else {
                Button(role: .close) { Task { await fermer() } }.tint(Jeton.texte)
            }
        }
        if !lectureSeule {
            ToolbarItemGroup(placement: .topBarTrailing) {
                if !modele.espaces.coupes.contains("tasks") {
                    Button("Créer une tâche avec le texte choisi", systemImage: "checklist") { enTache() }
                        .disabled(!peutDessiner || page.selection.isEmpty)
                }
                Button("Ajouter un post-it", systemImage: "note.text.badge.plus") { page.postit() }.disabled(!peutDessiner)
            }
        }
    }

    /// Sous la barre, pas dedans : elle repliait les outils dans « … » dès qu'un camarade arrivait. On dessine au travers.
    @ViewBuilder
    private var presents: some View {
        if !page.pairs.isEmpty, phrase == nil {
            Presents(pairs: page.pairs, ou: "le tableau").dynamicTypeSize(...DynamicTypeSize.xxxLarge).padding(.top, 8).padding(.trailing, 16).allowsHitTesting(false).transition(.opacity)
        }
    }

    @ViewBuilder
    private var bandeau: some View {
        // Un état peut arriver sans que la page soit prête : l'ouverture n'a pas abouti, et elle réessaie seule.
        if page.phase != .fermee, let phrase {
            Bandeau(texte: phrase.texte, symbole: phrase.symbole).transition(.move(edge: .top).combined(with: .opacity))
        }
    }

    private var phrase: (texte: String, symbole: String)? {
        switch page.etat {
        case .horsLigne where page.phase != .prete: ("Hors connexion : le tableau s’ouvrira au retour du réseau.", "wifi.slash")
        case .horsLigne: ("Hors connexion. Tes traits partiront au retour du réseau : garde ce tableau ouvert.", "wifi.slash")
        case .complet: ("Trop de monde sur ce tableau pour l’instant : il s’ouvrira dès qu’une place se libère.", "person.2")
        case .lectureSeule: (modele.espaces.moi?.message ?? "Ce tableau se lit seulement.", "lock")
        default: nil
        }
    }

    private func indisponible(_ erreur: ErreurSurvol) -> some View {
        ContentUnavailableView {
            Label("Le tableau ne s’ouvre pas", systemImage: erreur == .horsLigne ? "wifi.slash" : "exclamationmark.triangle")
        } description: {
            Text(erreur == .horsLigne ? "Il faut du réseau pour l’ouvrir. Ce qui était enregistré est sur Survol." : erreur.phraseDEcran)
        } actions: {
            Button("Réessayer") {
                self.erreur = nil
                Task { await page.ouvrir() }
            }
            .buttonStyle(.plein)
        }
    }

    private func annoncer(_ avant: [MessagePont.Pair], _ apres: [MessagePont.Pair]) {
        if let arrive = apres.first(where: { !avant.contains($0) }) {
            AccessibilityNotification.Announcement("\(arrive.nom) a rejoint le tableau").post()
        } else if let parti = avant.first(where: { !apres.contains($0) }) {
            AccessibilityNotification.Announcement("\(parti.nom) a quitté le tableau").post()
        }
    }
}

/// Le titre dans la barre, avec le « Renommer » du système. En lecture seule, il se lit.
private struct TitreModifiable: ViewModifier {
    @Binding var titre: String
    let modifiable: Bool

    func body(content: Content) -> some View {
        if modifiable {
            content.navigationTitle($titre).toolbarTitleMenu { RenameButton() }
        } else {
            content.navigationTitle(titre)
        }
    }
}

private struct VueDuTableau: UIViewRepresentable {
    let page: PageTableau

    func makeUIView(context: Context) -> WKWebView { page.web }
    func updateUIView(_ web: WKWebView, context: Context) {}
}
