import SurvolKit
import SwiftUI
import UniformTypeIdentifiers
import WebKit

/// Une note : la lecture native d'abord, la page de l'éditeur dessous, prête à prendre sa place.
struct EcranNote: View {
    @Bindable var note: ModeleNote
    let espaces: EspaceActif
    let reveils: Int
    let supprimer: () async -> Void
    @Environment(\.scenePhase) private var phase
    @Environment(\.openURL) private var ouvrirAdresse

    var body: some View {
        ZStack {
            GeometryReader { zone in
                VueWeb(editeur: note.editeur, haut: zone.safeAreaInsets.top).ignoresSafeArea(.container, edges: .top)
            }
                .opacity(note.enDirect ? 1 : 0)
                .allowsHitTesting(note.enDirect)
                .accessibilityHidden(!note.enDirect)
            if !note.enDirect { lecture.transition(.opacity) }
        }
        .animation(.easeOut(duration: 0.12), value: note.enDirect)
        // Jusque sous le clavier : ses coins arrondis laissent voir ce qu'il y a derrière.
        .background { Jeton.fond.ignoresSafeArea() }
        .safeAreaInset(edge: .top) { bandeau }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            // La page garde 24 points sous la ligne où l'on écrit (`scroll-padding`) : le fondu ne la touche pas.
            if note.ecriture { PiedDeLEditeur(editeur: note.editeur, photos: note.photos).fonduAuDessus() }
        }
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { outils }
        .toolbar(note.ecriture ? .hidden : .automatic, for: .tabBar)
        .task(id: reveils) { await note.charger() }
        .onChange(of: phase) { _, phase in
            if phase != .active { note.editeur.enregistrerEnQuittant() }
        }
        .onChange(of: espaces.session.envois.photos(de: note.id)) { note.photos.accorder() }
        .modifier(SelecteursDePhoto(photos: note.photos) { await note.ajouter(photos: $0) })
        .modifier(ImageAgrandie(ouvreur: note.images.ouvreur) { note.annonce = .message($0) })
        .onChange(of: note.editeur.pairs) { avant, apres in annoncer(avant, apres) }
        .modifier(AlerteNote(annonce: $note.annonce) { oui in Task { await note.garderLeTexte(oui: oui) } })
        .confirmationDialog(
            "Écrire à \(destinataire) ?",
            isPresented: Binding(get: { note.courriel != nil }, set: { if !$0 { note.oublierLeCourriel() } }),
            titleVisibility: .visible,
            presenting: note.courriel
        ) { adresse in
            Button("Ouvrir Mail") { ouvrirAdresse(adresse) }
        }
    }

    private var destinataire: String {
        String((note.courriel?.absoluteString ?? "").dropFirst("mailto:".count).prefix { $0 != "?" })
    }

    @ViewBuilder
    private var lecture: some View {
        if let erreur = note.erreur {
            ContentUnavailableView {
                Label("Note indisponible", systemImage: "exclamationmark.triangle")
            } description: {
                Text(erreur)
            } actions: {
                Button("Réessayer") { Task { await note.charger() } }.buttonStyle(.plein)
            }
        } else {
            LectureNote(titre: note.titre, blocs: note.blocs, ouvrirLien: { note.ouvrir($0) }, defilement: $note.defilement, images: note.images, recherche: note.recherche)
                .background { AncreDeRecherche(recherche: note.recherche) }
                .redacted(reason: note.note == nil ? .placeholder : [])
        }
    }

    /// Ce qui empêche d'écrire, ou ce que devient le texte : toujours dit à l'écran.
    @ViewBuilder
    private var bandeau: some View {
        if note.enDirect, note.editeur.etat == .horsLigne {
            Bandeau(
                texte: note.editeur.fige
                    ? "Hors connexion : la note se lit seulement. Ton texte est gardé sur cet iPhone."
                    : "Hors connexion. Ce que tu écris est gardé et partira au retour du réseau."
            )
        } else if note.horsLigne {
            Bandeau(texte: "Hors connexion : la note se lit seulement.")
        }
    }

    @ToolbarContentBuilder
    private var outils: some ToolbarContent {
        if !note.editeur.pairs.isEmpty {
            ToolbarItem(placement: .topBarTrailing) { Presents(pairs: note.editeur.pairs) }
            ToolbarSpacer(.fixed, placement: .topBarTrailing)
        }
        ToolbarItem(placement: .topBarTrailing) {
            if note.ecriture {
                Button("OK") { Task { await note.terminer() } }.buttonStyle(.plein)
            } else if note.attend {
                ProgressView().accessibilityLabel("L’éditeur s’ouvre")
            } else {
                Button("Modifier") { Task { await note.modifier() } }
                    .disabled(!note.peutModifier)
                    .accessibilityHint(note.horsLigne ? "Modifier est impossible hors connexion." : "")
            }
        }
        ToolbarItem(placement: .topBarTrailing) { menu.tint(Jeton.texte) }
    }

    private var menu: some View {
        Menu("Actions de la note", systemImage: "ellipsis") {
            if !note.ecriture {
                Button("Rechercher dans la note", systemImage: "text.magnifyingglass") { note.chercher() }
                    .disabled(note.note == nil)
            }
            Group {
                Button(note.epinglee ? "Désépingler" : "Épingler", systemImage: note.epinglee ? "pin.slash" : "pin") {
                    Task { await note.epingler() }
                }
                Menu("Déplacer vers…", systemImage: "folder") {
                    ForEach(espaces.ouverts.filter { $0.slug != note.espace }) { espace in
                        Button(espace.name) { Task { await note.deplacer(vers: espace.slug) } }
                    }
                }
            }
            .disabled(espaces.lectureSeule || note.horsLigne)
            if let entiere = note.note {
                ShareLink("Partager le texte", item: entiere.body_md, subject: Text(note.titre))
                ShareLink("Exporter en Markdown", item: FichierMarkdown(titre: note.titre, md: entiere.body_md), preview: SharePreview(note.titre))
            }
            Button("Supprimer", systemImage: "trash", role: .destructive) { Task { await supprimer() } }.tint(Jeton.danger)
                .disabled(espaces.lectureSeule || note.horsLigne)
        }
    }

    private func annoncer(_ avant: [MessagePont.Pair], _ apres: [MessagePont.Pair]) {
        if let arrive = apres.first(where: { !avant.contains($0) }) {
            AccessibilityNotification.Announcement("\(arrive.nom) a rejoint la note").post()
        } else if let parti = avant.first(where: { !apres.contains($0) }) {
            AccessibilityNotification.Announcement("\(parti.nom) a quitté la note").post()
        }
    }
}

// MARK: Les morceaux

/// La même `WKWebView` à chaque fois : elle appartient au modèle, SwiftUI ne fait que la poser.
private struct VueWeb: UIViewRepresentable {
    let editeur: EditeurWeb
    let haut: CGFloat

    func makeUIView(context: Context) -> WKWebView { editeur.web }
    func updateUIView(_ web: WKWebView, context: Context) { editeur.laisser(enHaut: haut) }
}

/// Ce que devient ce qu'on écrit ou dessine, sous la barre : dans une note et dans un tableau.
struct Bandeau: View {
    let texte: String
    var symbole = "wifi.slash"

    var body: some View {
        Label(texte, systemImage: symbole)
            .font(.footnote)
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
            .modifier(VerreLisible(forme: .capsule))
            .padding(.horizontal)
            .padding(.top, 4)
            .accessibilityElement(children: .combine)
    }
}

/// Qui est sur la note ou le tableau : deux pastilles au plus, puis « +3 ».
struct Presents: View {
    let pairs: [MessagePont.Pair]
    var ou = "la note"
    @ScaledMetric(relativeTo: .caption) private var taille: CGFloat = 30

    var body: some View {
        HStack(spacing: -8) {
            ForEach(Array(pairs.prefix(2).enumerated()), id: \.offset) { _, pair in
                Text(pair.initiales)
                    .font(.caption.bold())
                    .foregroundStyle(Jeton.fond)
                    .frame(width: taille, height: taille)
                    .background(CouleurEspace(cle: pair.couleur, usage: .texte), in: .circle)
                    .overlay { Circle().stroke(Jeton.fond, lineWidth: 1.5) }
            }
            if pairs.count > 2 {
                Text("+\(pairs.count - 2)").font(.caption.bold()).padding(.leading, 12)
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Sur \(ou) : \(pairs.map(\.nom).formatted(.list(type: .and)))")
    }
}

/// La note en fichier `.md`, écrite seulement quand la feuille de partage le demande.
private struct FichierMarkdown: Transferable {
    let titre: String
    let md: String

    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(exportedContentType: UTType(filenameExtension: "md") ?? .plainText) { note in
            SentTransferredFile(try Partage.ecrire(titre: note.titre, md: note.md))
        }
    }
}

/// Une image de la note, en grand, dans l'aperçu du système.
private struct ImageAgrandie: ViewModifier {
    @Bindable var ouvreur: OuvreurFichiers
    let dire: (String) -> Void

    func body(content: Content) -> some View {
        content
            .fullScreenCover(item: $ouvreur.apercu) { ouvert in
                ApercuSysteme(url: ouvert.url) { ouvreur.apercu = nil }.ignoresSafeArea()
            }
            .onChange(of: ouvreur.avis?.texte) { _, texte in
                guard let texte else { return }
                ouvreur.avis = nil
                dire(texte)
            }
    }
}

// MARK: Les annonces

private struct AlerteNote: ViewModifier {
    @Binding var annonce: ModeleNote.Annonce?
    let garderLeTexte: (Bool) -> Void

    func body(content: Content) -> some View {
        content.alert(
            titre,
            isPresented: Binding(get: { annonce != nil }, set: { if !$0 { annonce = nil } }),
            presenting: annonce
        ) { annonce in
            switch annonce {
            case .message: Button("OK") {}
            case .garder:
                Button("Garder mon texte") { garderLeTexte(true) }
                Button("Abandonner ce texte", role: .destructive) { garderLeTexte(false) }
            }
        }
    }

    private var titre: String {
        switch annonce {
        case .message(let texte): texte
        case .garder: "Tu n’as plus accès à cette note, et ton dernier texte n’a pas été envoyé. Garde-le dans une nouvelle note : si tu l’abandonnes, il sera perdu."
        case nil: ""
        }
    }
}
