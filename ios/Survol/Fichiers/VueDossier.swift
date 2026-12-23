import PhotosUI
import SurvolKit
import SwiftUI
import UniformTypeIdentifiers

/// Un fichier choisi dans Photos : copié par le système dans un dossier temporaire, que nous recopions aussitôt dans `envois/`.
struct FichierDePhotos: Transferable {
    let url: URL
    let nom: String

    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(importedContentType: .item) { recu in
            let dossier = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
            try FileManager.default.createDirectory(at: dossier, withIntermediateDirectories: true)
            let copie = dossier.appendingPathComponent(recu.file.lastPathComponent)
            try FileManager.default.copyItem(at: recu.file, to: copie)
            try? FileManager.default.setAttributes([.protectionKey: FileProtectionType.completeUnlessOpen], ofItemAtPath: copie.path)
            return FichierDePhotos(url: copie, nom: recu.file.lastPathComponent)
        }
    }
}

/// Le contenu d'un espace ou d'un dossier : sous-dossiers, fichiers, recherche, tri, envoi.
struct VueDossier: View {
    let lieu: Lieu
    let session: Session
    let espaces: EspaceActif
    let modele: ModeleFichiers
    let espaceDeNoms: Namespace.ID

    @AppStorage("tri-fichiers") private var triBrut = TriFichiers.nom.rawValue
    @State private var recherche = ""
    @State private var resultats: [Fichier] = []
    /// La recherche à laquelle le serveur a répondu.
    @State private var repondue = ""
    @State private var photos = false
    @State private var choixPhotos: [PhotosPickerItem] = []
    @State private var importer = false
    @State private var appareil = false
    @State private var nouveauDossier = false
    @State private var corbeille = false
    @Environment(\.teinte) private var teinte
    @State private var aRenommer: Cible?
    @State private var aDeplacer: Cible?
    @State private var saisie = ""
    /// Le dossier sous le fichier qu'on glisse.
    @State private var vise: Int?

    private var tri: TriFichiers { TriFichiers(rawValue: triBrut) ?? .nom }
    private var espace: Espace? { espaces.espace(lieu.espace) }
    private var ecriture: Bool { !espaces.lectureSeule }
    private typealias Contenu = (dossiers: [Dossier], fichiers: [Fichier])

    private var titre: String {
        lieu.dossier.flatMap { modele.arbre.dossier($0)?.name } ?? espace?.name ?? "Fichiers"
    }

    private var texteRecherche: String { recherche.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        liste
            .modifier(SelecteursDEnvoi(
                photos: $photos, choixPhotos: $choixPhotos, importer: $importer, appareil: $appareil,
                envoyer: { sources in modele.envois.ajouter(sources, dans: lieu, stockage: modele.stockage) }
            ))
            // Ce qu'on y restaure revient dans la liste.
            .sheet(isPresented: $corbeille, onDismiss: { Task { await modele.chargerTout(lieu) } }) {
                NavigationStack {
                    EcranCorbeille(session: session, espaces: espaces)
                        .toolbar {
                            ToolbarItem(placement: .cancellationAction) { Button(role: .close) { corbeille = false }.tint(Jeton.texte) }
                        }
                }
            }
            .alert("Nouveau dossier", isPresented: $nouveauDossier) {
                TextField("Nom du dossier", text: $saisie)
                Button("Créer") { let nom = saisie; Task { await modele.creerDossier(nom, dans: lieu) } }
                Button("Annuler", role: .cancel) {}
            }
            .modifier(DialoguesFichiers(
                modele: modele, espaces: espaces, aRenommer: $aRenommer, aDeplacer: $aDeplacer,
                saisie: $saisie, renommer: renommer
            ))
    }

    private var liste: some View {
        // Trié une fois par rendu : la liste et l'état vide s'en servent.
        let contenu: Contenu = (modele.sousDossiers(de: lieu), modele.fichiers(de: lieu, tri: tri))
        return List {
            if !texteRecherche.isEmpty {
                sectionResultats
            } else {
                sectionDossiers(contenu.dossiers)
                sectionFichiers(contenu.fichiers)
                if modele.chargement(de: lieu) == .premier, contenu.dossiers.isEmpty, contenu.fichiers.isEmpty {
                    LignesFantomesFichiers()
                }
            }
        }
        .accessibilityIdentifier("ecran-fichiers")
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(Jeton.fond)
        .navigationTitle(titre)
        .navigationBarTitleDisplayMode(.large)
        .contentMargins(.bottom, 88, for: .scrollContent)
        .overlay { etatVide(contenu) }
        .overlay(alignment: .bottomTrailing) { if ecriture { ajouter } }
        .onAppear { modele.montrerLaCopie(lieu) }
        .searchable(text: $recherche, prompt: "Chercher dans « \(espace?.name ?? "cet espace") »")
        .task(id: texteRecherche) { await chercher() }
        .task(id: session.reveils) {
            await modele.chargerTout(lieu)
            modele.envois.reprendreTout()
        }
        .refreshable { await modele.chargerTout(lieu) }
        .toolbar { barreDOutils }
        .safeAreaInset(edge: .top, spacing: 0) { lectureSeule }
        .bandeauHorsLigne(modele.horsLigne)
        .safeAreaInset(edge: .bottom, spacing: 0) { piedDePage }
        .animation(.snappy, value: modele.envois.transferts.count)
        .animation(.snappy, value: modele.telechargement?.id)
        .animation(.default, value: triBrut)
        .sensoryFeedback(.success, trigger: modele.envois.finis)
        .sensoryFeedback(.alignment, trigger: vise) { _, dossier in dossier != nil }
    }

    // MARK: Les listes

    @ViewBuilder
    private func sectionDossiers(_ dossiers: [Dossier]) -> some View {
        if !dossiers.isEmpty {
            Section {
                ForEach(dossiers) { dossier in
                    NavigationLink(value: Lieu(espace: lieu.espace, dossier: dossier.id)) {
                        LigneDossier(dossier: dossier, couleur: espace?.color ?? "")
                    }
                    .dropDestination(for: String.self) { textes, _ in
                        deposer(textes, dans: dossier)
                    } isTargeted: { dessus in
                        if dessus, ecriture { vise = dossier.id } else if vise == dossier.id { vise = nil }
                    }
                    .listRowInsets(.vertical, 0)
                    .listRowBackground(vise == dossier.id ? teinte.opacity(0.15) : nil)
                    .contextMenu {
                        if ecriture { menu(.dossier(dossier)) }
                    } preview: {
                        ApercuFichier { LigneDossier(dossier: dossier, couleur: espace?.color ?? "") }
                    }
                    .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                        if ecriture {
                            Button("Supprimer", systemImage: "trash", role: .destructive) { supprimer(.dossier(dossier)) }
                        }
                    }
                    .accessibilityActions { if ecriture { actions(.dossier(dossier)) } }
                }
            }
        }
    }

    @ViewBuilder
    private func sectionFichiers(_ fichiers: [Fichier]) -> some View {
        if !fichiers.isEmpty {
            Section {
                ForEach(fichiers) { fichier in ligne(fichier, chemin: nil) }
            } footer: {
                if modele.tronques.contains(lieu) {
                    Text("Seuls les 200 fichiers les plus récents sont montrés. Utilise la recherche pour trouver les autres.").foregroundStyle(Jeton.texte2)
                }
            }
        }
    }

    @ViewBuilder
    private var sectionResultats: some View {
        if !resultats.isEmpty {
            Section {
                ForEach(resultats) { f in ligne(f, chemin: chemin(de: f)) }
            }
        }
    }

    private func ligne(_ fichier: Fichier, chemin: String?) -> some View {
        Button { modele.ouvrir(fichier) } label: {
            LigneFichier(
                fichier: fichier, chemin: chemin, vignettes: modele.vignettes,
                progression: modele.progression(de: fichier), espaceDeNoms: espaceDeNoms
            )
        }
            .buttonStyle(.plain)
            .listRowInsets(.vertical, 0)
            .contextMenu {
                Button("Ouvrir", systemImage: "eye") { modele.ouvrir(fichier) }
                if ecriture, fichier.estMarkdown {
                    Button("Modifier", systemImage: "square.and.pencil") { modele.ouvrir(fichier, modifier: true) }
                }
                Button("Partager", systemImage: "square.and.arrow.up") { modele.partager(fichier) }
                Button("Enregistrer dans Fichiers", systemImage: "square.and.arrow.down") { modele.enregistrer(fichier) }
                if ecriture {
                    Divider()
                    menu(.fichier(fichier))
                }
            } preview: {
                ApercuFichier { LigneFichier(fichier: fichier, chemin: chemin, vignettes: modele.vignettes) }
            }
            .glissable(fichier, si: ecriture)
            .swipeActions(edge: .leading, allowsFullSwipe: false) {
                Button("Partager", systemImage: "square.and.arrow.up") { modele.partager(fichier) }.tint(teinte)
            }
            .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                if ecriture { Button("Supprimer", systemImage: "trash", role: .destructive) { supprimer(.fichier(fichier)) } }
            }
            .accessibilityActions {
                if ecriture, fichier.estMarkdown { Button("Modifier") { modele.ouvrir(fichier, modifier: true) } }
                Button("Partager") { modele.partager(fichier) }
                Button("Enregistrer dans Fichiers") { modele.enregistrer(fichier) }
                if ecriture { actions(.fichier(fichier)) }
            }
    }

    /// Où est rangé un fichier trouvé par la recherche : « Cours / Réseaux », ou rien à la racine.
    private func chemin(de fichier: Fichier) -> String? {
        guard let d = fichier.folder else { return nil }
        let noms = modele.arbre.chemin(jusqua: d).map(\.name)
        return noms.isEmpty ? nil : noms.joined(separator: " / ")
    }

    // MARK: Gestes sur un élément

    @ViewBuilder
    private func menu(_ cible: Cible) -> some View {
        Button("Renommer", systemImage: "pencil") { demanderRenommage(cible) }
        Button("Déplacer…", systemImage: "folder") { aDeplacer = cible }
        Button("Supprimer", systemImage: "trash", role: .destructive) { supprimer(cible) }.tint(Jeton.danger)
    }

    /// Les mêmes gestes pour VoiceOver (menu des actions du rotor).
    @ViewBuilder
    private func actions(_ cible: Cible) -> some View {
        Button("Renommer") { demanderRenommage(cible) }
        Button("Déplacer") { aDeplacer = cible }
        Button("Supprimer") { supprimer(cible) }
    }

    /// Seulement des fichiers de cette liste, et pas dans le dossier où ils sont déjà.
    private func deposer(_ textes: [String], dans dossier: Dossier) -> Bool {
        let ids = Set(textes.compactMap(FichierGlisse.id))
        let glisses = modele.fichiers(de: lieu, tri: tri).filter { ids.contains($0.id) && $0.folder != dossier.id }
        guard ecriture, !glisses.isEmpty else { return false }
        Task { await modele.ranger(glisses, dans: dossier) }
        return true
    }

    private func demanderRenommage(_ cible: Cible) {
        switch cible {
        case .fichier(let f): saisie = NomsFichiers.decouper(f.name).base
        case .dossier(let d): saisie = d.name
        }
        aRenommer = cible
    }

    private func renommer(_ cible: Cible, _ texte: String) {
        Task {
            switch cible {
            case .fichier(let f): await modele.renommer(f, saisi: texte)
            case .dossier(let d): await modele.renommer(d, saisi: texte)
            }
        }
    }

    private func supprimer(_ cible: Cible) {
        if case .fichier(let f) = cible { withAnimation(.snappy) { resultats.removeAll { $0.id == f.id } } }
        Task {
            switch cible {
            case .fichier(let f): await modele.supprimer(f)
            case .dossier(let d): await modele.supprimer(d)
            }
        }
    }

    private func chercher() async {
        let texte = texteRecherche
        guard !texte.isEmpty else {
            resultats = []
            repondue = ""
            return
        }
        // Tout de suite, ce que l'app a déjà ; le serveur complète à la suite, une fois la frappe arrêtée.
        resultats = modele.trouverIci(texte, espace: lieu.espace, deja: resultats)
        try? await Task.sleep(for: .milliseconds(300))
        guard !Task.isCancelled else { return }
        let duServeur = await modele.chercher(texte, espace: lieu.espace)
        guard !Task.isCancelled else { return }
        resultats = Recherche.completer(resultats, avec: duServeur ?? [])
        repondue = texte
    }

    // MARK: Barre d'outils, bandeaux, états

    @ToolbarContentBuilder
    private var barreDOutils: some ToolbarContent {
        ToolbarItem(placement: .topBarTrailing) {
            Menu {
                Picker("Trier par", selection: $triBrut) {
                    Text("Nom").tag(TriFichiers.nom.rawValue)
                    Text("Date de modification").tag(TriFichiers.date.rawValue)
                    Text("Taille").tag(TriFichiers.taille.rawValue)
                }
                Divider()
                Button("Corbeille", systemImage: "trash") { corbeille = true }
            } label: {
                Label("Tri et corbeille", systemImage: "ellipsis")
            }
            .tint(Jeton.texte)
        }
    }

    /// En bas à droite, comme partout ; au-dessus du pied de page, que la zone sûre écarte.
    private var ajouter: some View {
        MenuPlus(titre: "Ajouter") {
            Button("Photos et vidéos", systemImage: "photo.on.rectangle") { photos = true }
            Button("Fichiers", systemImage: "folder") { importer = true }
            if AppareilPhoto.disponible {
                Button("Prendre une photo", systemImage: "camera") { appareil = true }
            }
            Divider()
            Button("Nouveau dossier", systemImage: "folder.badge.plus") {
                saisie = ""
                nouveauDossier = true
            }
            .disabled(!modele.arbre.peutCreer(dans: lieu.dossier))
        }
        .accessibilityHint("Envoyer des photos ou des fichiers, ou créer un dossier")
        .padding()
    }

    @ViewBuilder
    private var lectureSeule: some View {
        if espaces.lectureSeule {
            Label(espaces.moi?.message ?? "Ton compte est en lecture seule.", systemImage: "lock")
                .font(.footnote)
                .foregroundStyle(Jeton.texte2)
                .padding(.horizontal)
                .padding(.bottom, 8)
        }
    }

    private var piedDePage: some View {
        VStack(spacing: 0) {
            if let f = modele.telechargement { BandeauTelechargement(fichier: f) { modele.annulerTelechargement() } }
            PanneauEnvois(envois: modele.envois)
            VueAvis(avis: Bindable(modele).avis)
            VueAvis(avis: Bindable(modele.envois).avis)
        }
    }

    @ViewBuilder
    private func etatVide(_ contenu: Contenu) -> some View {
        if !texteRecherche.isEmpty {
            if resultats.isEmpty {
                if repondue == texteRecherche { AucunResultat(texte: texteRecherche) } else { AttenteDiscrete() }
            }
        } else if case .echec(let erreur) = modele.chargement(de: lieu), contenu.dossiers.isEmpty, contenu.fichiers.isEmpty {
            EchecDEcran(titre: "Tes fichiers ne s’affichent pas", erreur: erreur, phrase: erreur.phrase) { await modele.chargerTout(lieu) }
        } else if modele.chargement(de: lieu) == .pret, contenu.dossiers.isEmpty, contenu.fichiers.isEmpty {
            ContentUnavailableView {
                Label(lieu.dossier == nil ? "Cet espace est vide" : "Ce dossier est vide", systemImage: "folder")
            } description: {
                Text(ecriture ? "Envoie une photo ou un fichier, ou crée un dossier." : "Il n’y a rien ici.")
            } actions: {
                if ecriture { Button("Envoyer des fichiers") { importer = true }.buttonStyle(.plein) }
            }
        }
    }
}

/// Les trois sélecteurs du système pour envoyer : Photos (sans demander l'accès à toute la photothèque), Fichiers, appareil photo.
private struct SelecteursDEnvoi: ViewModifier {
    @Binding var photos: Bool
    @Binding var choixPhotos: [PhotosPickerItem]
    @Binding var importer: Bool
    @Binding var appareil: Bool
    let envoyer: ([SourceEnvoi]) -> Void

    func body(content: Content) -> some View {
        content
            .photosPicker(isPresented: $photos, selection: $choixPhotos, maxSelectionCount: 20, matching: .any(of: [.images, .videos]))
            .onChange(of: choixPhotos) { _, choix in
                guard !choix.isEmpty else { return }
                choixPhotos = []
                Task {
                    // Une par une : chaque photo part dès qu'elle est prête, sans attendre les autres.
                    for item in choix {
                        if let f = try? await item.loadTransferable(type: FichierDePhotos.self) {
                            envoyer([SourceEnvoi(url: f.url, nom: f.nom, effacerApres: true)])
                        }
                    }
                }
            }
            .fileImporter(isPresented: $importer, allowedContentTypes: [.item], allowsMultipleSelection: true) { resultat in
                guard case .success(let urls) = resultat else { return }
                envoyer(urls.map { SourceEnvoi(url: $0, nom: $0.lastPathComponent, accesProtege: true) })
            }
            .fullScreenCover(isPresented: $appareil) {
                AppareilPhoto { url in
                    appareil = false
                    if let url { envoyer([SourceEnvoi(url: url, nom: url.lastPathComponent, effacerApres: true)]) }
                }
                .ignoresSafeArea()
            }
    }
}

/// Renommer (avec le nom à taper), choisir où déplacer.
private struct DialoguesFichiers: ViewModifier {
    let modele: ModeleFichiers
    let espaces: EspaceActif
    @Binding var aRenommer: Cible?
    @Binding var aDeplacer: Cible?
    @Binding var saisie: String
    let renommer: (Cible, String) -> Void

    func body(content: Content) -> some View {
        content
            .alert("Renommer", isPresented: Binding(get: { aRenommer != nil }, set: { if !$0 { aRenommer = nil } }), presenting: aRenommer) { cible in
                TextField("Nom", text: $saisie)
                Button("Renommer") { renommer(cible, saisie) }
                Button("Annuler", role: .cancel) {}
            } message: { cible in
                if let ext = extensionConservee(cible) { Text("L’extension « \(ext) » est conservée.") }
            }
            .sheet(item: $aDeplacer) { cible in
                FeuilleDeplacement(cible: cible, modele: modele, espaces: espaces)
            }
    }

    /// L'extension d'un fichier ne change jamais (règle du serveur) : on le dit dans la boîte de dialogue.
    private func extensionConservee(_ cible: Cible) -> String? {
        guard case .fichier(let f) = cible else { return nil }
        let ext = NomsFichiers.decouper(f.name).extension
        return ext.isEmpty ? nil : ext
    }
}
