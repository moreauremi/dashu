import SurvolKit
import SwiftUI

/// Un fichier Markdown : lu comme une note, et « Modifier » en fait une vraie note, qui s'ouvre ici en écriture.
/// L'original va dans la corbeille : c'est dit avant, et le serveur ne change rien s'il refuse.
struct ApercuMarkdown: View {
    let ouvert: FichierOuvert
    let session: Session
    let espaces: EspaceActif
    /// Le fichier est devenu une note : il quitte les listes.
    let converti: (Fichier) -> Void
    let fermer: () -> Void

    @State private var blocs: [BlocNote]?
    /// Pas du texte UTF-8, ou trop long pour une note : l'aperçu du système s'en charge.
    @State private var illisible = false
    @State private var demande = false
    @State private var enCours = false
    @State private var erreur: String?
    @State private var notes: ModeleNotes
    /// La note tirée du fichier, puis celle qu'on montre, une fois son modèle prêt à écrire.
    @State private var tiree: ResumeNote?
    @State private var montree: ResumeNote?

    init(ouvert: FichierOuvert, session: Session, espaces: EspaceActif, converti: @escaping (Fichier) -> Void, fermer: @escaping () -> Void) {
        self.ouvert = ouvert
        self.session = session
        self.espaces = espaces
        self.converti = converti
        self.fermer = fermer
        _notes = State(initialValue: ModeleNotes(session: session, espaces: espaces))
    }

    private var fichier: Fichier { ouvert.fichier }
    private var titre: String { NomsFichiers.decouper(fichier.name).base }

    var body: some View {
        if illisible {
            ApercuSysteme(url: ouvert.url, fermer: fermer).ignoresSafeArea()
        } else {
            NavigationStack {
                contenu
                    .toolbar {
                        ToolbarItem(placement: .cancellationAction) { Button(role: .close, action: fermer).tint(Jeton.texte) }
                    }
            }
            // En écriture, un glissé vers le bas ne ferme pas la note.
            .interactiveDismissDisabled(montree != nil || enCours)
            .onChange(of: notes.ouverte?.id) { _, id in
                if id != nil, montree == nil { montree = tiree }
            }
        }
    }

    @ViewBuilder
    private var contenu: some View {
        if let montree {
            NoteOuverte(resume: montree, modele: notes, espaces: espaces, reveils: session.reveils)
        } else {
            lecture
        }
    }

    private var lecture: some View {
        LectureNote(titre: titre, blocs: blocs ?? [], ouvrirLien: suivre, defilement: .constant(0))
            .background(Jeton.fond)
            .navigationBarTitleDisplayMode(.inline)
            .overlay { if blocs == nil { AttenteDiscrete() } }
            .toolbar { outils }
            .confirmationDialog("Modifier « \(fichier.name) » comme une note ?", isPresented: $demande, titleVisibility: .visible) {
                Button("Modifier") { convertir() }
                Button("Annuler", role: .cancel) {}
            } message: {
                Text("Son texte devient une note, au même endroit. Le fichier d’origine va dans la corbeille : tu peux l’y reprendre.")
            }
            .alert("Le fichier n’a pas changé", isPresented: Binding(get: { erreur != nil }, set: { if !$0 { erreur = nil } }), presenting: erreur) { _ in
                Button("OK") {}
            } message: { texte in
                Text(texte)
            }
            .task { await lire() }
    }

    @ToolbarContentBuilder
    private var outils: some ToolbarContent {
        ToolbarItem(placement: .topBarTrailing) { ShareLink(item: ouvert.url).tint(Jeton.texte) }
        if !espaces.lectureSeule {
            ToolbarSpacer(.fixed, placement: .topBarTrailing)
            ToolbarItem(placement: .topBarTrailing) {
                if enCours {
                    ProgressView().accessibilityLabel("Le fichier devient une note")
                } else {
                    Button("Modifier") { demande = true }
                }
            }
        }
    }

    // MARK: Lire

    private func lire() async {
        guard blocs == nil else { return }
        guard let texte = await Self.texte(ouvert.url) else {
            illisible = true
            return
        }
        blocs = await ModeleNote.decouper(texte)
        if ouvert.modifier, !espaces.lectureSeule { demande = true }
    }

    /// `nil` : pas de l'UTF-8, ou plus de 200 000 caractères, la limite d'une note sur le serveur (`BODY_MAX_CHARS`).
    @concurrent private nonisolated static func texte(_ url: URL) async -> String? {
        guard let octets = try? Data(contentsOf: url), octets.count <= 800_003,
              let texte = String(bytes: octets, encoding: .utf8) else { return nil }
        return texte.hasPrefix("\u{FEFF}") ? String(texte.dropFirst()) : texte
    }

    /// Le filtre des notes ; un lien vers une note de Survol s'ouvre dans Safari, un `mailto:` ne s'ouvre pas d'ici.
    private func suivre(_ adresse: URL) {
        switch LienNote(adresse, serveur: session.serveur) {
        case .note?, .web?: UIApplication.shared.open(PagesDuSite.url(adresse.absoluteString, serveur: session.serveur))
        case .courriel?, nil: break
        }
    }

    // MARK: Modifier

    private func convertir() {
        guard !enCours else { return }
        enCours = true
        Task {
            do {
                let fait = try await session.client.enNote(fichier: fichier.id)
                converti(fichier)
                tiree = fait.note.resume
                // Le modèle de la note arrive aussitôt, et `montree` avec lui ; l'éditeur s'ouvre pendant ce temps.
                await notes.ecrire(dans: fait.note)
            } catch {
                session.noter(error)
                erreur = Self.phrase(error)
            }
            enCours = false
        }
    }

    private static func phrase(_ erreur: any Error) -> String {
        let erreur = (erreur as? ErreurSurvol) ?? .illisible
        return erreur.routeInconnue ? "Modifier un fichier n’est pas encore possible sur ton serveur. Tu peux le lire et le partager." : erreur.phrase
    }
}
