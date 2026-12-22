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

    @AppStorage("tri-fichiers") private var triBrut = TriFichiers.nom.rawValue
    @State private var recherche = ""
    @State private var resultats: [Fichier]?
    @State private var photos = false
    @State private var choixPhotos: [PhotosPickerItem] = []
    @State private var importer = false
    @State private var appareil = false
    @State private var nouveauDossier = false
    @State private var aRenommer: Cible?
    @State private var aDeplacer: Cible?
    @State private var aSupprimer: Cible?
    @State private var saisie = ""

    private var tri: TriFichiers { TriFichiers(rawValue: triBrut) ?? .nom }
    private var espace: Espace? { espaces.espace(lieu.espace) }
    private var ecriture: Bool { !espaces.lectureSeule }
    private var contenu: (dossiers: [Dossier], fichiers: [Fichier]) {
        (modele.sousDossiers(de: lieu), modele.fichiers(de: lieu, tri: tri))
    }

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
            .alert("Nouveau dossier", isPresented: $nouveauDossier) {
                TextField("Nom du dossier", text: $saisie)
                Button("Créer") { let nom = saisie; Task { await modele.creerDossier(nom, dans: lieu) } }
                Button("Annuler", role: .cancel) {}
            }
            .modifier(DialoguesFichiers(
                modele: modele, espaces: espaces, aRenommer: $aRenommer, aDeplacer: $aDeplacer, aSupprimer: $aSupprimer,
                saisie: $saisie, renommer: renommer, supprimer: supprimer
            ))
    }

    private var liste: some View {
        List {
            if !texteRecherche.isEmpty {
                sectionResultats
            } else {
                sectionDossiers
                sectionFichiers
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
        .overlay { etatVide }
        .searchable(text: $recherche, prompt: "Chercher dans « \(espace?.name ?? "cet espace") »")
        .task(id: texteRecherche) { await chercher() }
        .task(id: session.reveils) {
            await modele.chargerTout(lieu)
            modele.envois.reprendreTout()
        }
        .refreshable { await modele.chargerTout(lieu) }
        .toolbar { barreDOutils }
        .safeAreaInset(edge: .top, spacing: 0) { bandeauDuHaut }
        .safeAreaInset(edge: .bottom, spacing: 0) { piedDePage }
        .animation(.default, value: modele.envois.transferts.count)
        .animation(.default, value: modele.avis?.id)
        .sensoryFeedback(.success, trigger: modele.envois.finis)
        .sensoryFeedback(trigger: modele.avis?.id) { _, _ in modele.avis?.sorte == .echec ? .error : nil }
    }

    // MARK: Les listes

    @ViewBuilder
    private var sectionDossiers: some View {
        if !contenu.dossiers.isEmpty {
            Section {
                ForEach(contenu.dossiers) { dossier in
                    NavigationLink(value: Lieu(espace: lieu.espace, dossier: dossier.id)) {
                        LigneDossier(dossier: dossier, couleur: espace?.color ?? "")
                    }
                    .listRowInsets(.vertical, 0)
                    .contextMenu { if ecriture { menu(.dossier(dossier)) } }
                    .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                        if ecriture {
                            // Sans le rôle « destructive » : la ligne ne part qu'après la confirmation.
                            Button("Supprimer", systemImage: "trash") { aSupprimer = .dossier(dossier) }.tint(.red)
                        }
                    }
                    .accessibilityActions { if ecriture { actions(.dossier(dossier)) } }
                }
            }
        }
    }

    @ViewBuilder
    private var sectionFichiers: some View {
        if !contenu.fichiers.isEmpty {
            Section {
                ForEach(contenu.fichiers) { fichier in ligne(fichier, chemin: nil) }
            } footer: {
                if modele.tronques.contains(lieu) {
                    Text("Seuls les 200 fichiers les plus récents sont montrés. Utilise la recherche pour trouver les autres.")
                }
            }
        }
    }

    @ViewBuilder
    private var sectionResultats: some View {
        if let resultats, !resultats.isEmpty {
            Section {
                ForEach(resultats) { f in ligne(f, chemin: chemin(de: f)) }
            }
        }
    }

    private func ligne(_ fichier: Fichier, chemin: String?) -> some View {
        Button { modele.ouvrir(fichier) } label: { LigneFichier(fichier: fichier, chemin: chemin) }
            .buttonStyle(.plain)
            .listRowInsets(.vertical, 0)
            .contextMenu {
                Button("Ouvrir", systemImage: "eye") { modele.ouvrir(fichier) }
                Button("Partager", systemImage: "square.and.arrow.up") { modele.partager(fichier) }
                Button("Enregistrer dans Fichiers", systemImage: "square.and.arrow.down") { modele.enregistrer(fichier) }
                if ecriture {
                    Divider()
                    menu(.fichier(fichier))
                }
            }
            .swipeActions(edge: .leading, allowsFullSwipe: false) {
                Button("Partager", systemImage: "square.and.arrow.up") { modele.partager(fichier) }.tint(.accentColor)
            }
            .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                if ecriture { Button("Supprimer", systemImage: "trash") { aSupprimer = .fichier(fichier) }.tint(.red) }
            }
            .accessibilityActions {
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
        Button("Supprimer", systemImage: "trash", role: .destructive) { aSupprimer = cible }
    }

    /// Les mêmes gestes pour VoiceOver (menu des actions du rotor).
    @ViewBuilder
    private func actions(_ cible: Cible) -> some View {
        Button("Renommer") { demanderRenommage(cible) }
        Button("Déplacer") { aDeplacer = cible }
        Button("Supprimer") { aSupprimer = cible }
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
        Task {
            switch cible {
            case .fichier(let f): await modele.supprimer(f)
            case .dossier(let d): await modele.supprimer(d)
            }
            resultats = resultats?.filter { if case .fichier(let f) = cible { $0.id != f.id } else { true } }
        }
    }

    private func chercher() async {
        guard !texteRecherche.isEmpty else {
            resultats = nil
            return
        }
        resultats = nil
        // Une pause : on ne questionne pas le serveur à chaque lettre.
        try? await Task.sleep(for: .milliseconds(350))
        guard !Task.isCancelled else { return }
        resultats = await modele.chercher(texteRecherche, espace: lieu.espace)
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
            } label: {
                Label("Trier", systemImage: "arrow.up.arrow.down")
            }
            .tint(Jeton.texte)
        }
        if ecriture {
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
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
                } label: {
                    Label("Ajouter", systemImage: "plus")
                }
                .accessibilityHint("Envoyer des photos ou des fichiers, ou créer un dossier")
            }
        }
    }

    @ViewBuilder
    private var bandeauDuHaut: some View {
        if modele.horsLigne || espaces.lectureSeule {
            VStack(spacing: 8) {
                if modele.horsLigne { BandeauHorsLigne() }
                if espaces.lectureSeule {
                    Label(espaces.moi?.message ?? "Ton compte est en lecture seule.", systemImage: "lock")
                        .font(.footnote)
                        .foregroundStyle(Jeton.texte2)
                }
            }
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
    private var etatVide: some View {
        if !texteRecherche.isEmpty {
            if let resultats, resultats.isEmpty {
                ContentUnavailableView.search(text: texteRecherche)
            } else if resultats == nil {
                ProgressView().accessibilityLabel("Recherche en cours")
            }
        } else if case .echec(let erreur) = modele.chargement(de: lieu), contenu.dossiers.isEmpty, contenu.fichiers.isEmpty {
            ContentUnavailableView {
                Label("Tes fichiers ne s’affichent pas", systemImage: "wifi.exclamationmark")
            } description: {
                Text(erreur.phrase)
            } actions: {
                Button("Réessayer") { Task { await modele.chargerTout(lieu) } }.buttonStyle(.glassProminent)
            }
        } else if modele.chargement(de: lieu) == .pret, contenu.dossiers.isEmpty, contenu.fichiers.isEmpty {
            ContentUnavailableView {
                Label(lieu.dossier == nil ? "Cet espace est vide" : "Ce dossier est vide", systemImage: "folder")
            } description: {
                Text(ecriture ? "Envoie une photo ou un fichier, ou crée un dossier." : "Il n’y a rien ici.")
            } actions: {
                if ecriture { Button("Envoyer des fichiers") { importer = true }.buttonStyle(.glassProminent) }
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
                    var sources: [SourceEnvoi] = []
                    for item in choix {
                        if let f = try? await item.loadTransferable(type: FichierDePhotos.self) {
                            sources.append(SourceEnvoi(url: f.url, nom: f.nom, effacerApres: true))
                        }
                    }
                    envoyer(sources)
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

/// Renommer (avec le nom à taper), confirmer une suppression, choisir où déplacer.
private struct DialoguesFichiers: ViewModifier {
    let modele: ModeleFichiers
    let espaces: EspaceActif
    @Binding var aRenommer: Cible?
    @Binding var aDeplacer: Cible?
    @Binding var aSupprimer: Cible?
    @Binding var saisie: String
    let renommer: (Cible, String) -> Void
    let supprimer: (Cible) -> Void

    func body(content: Content) -> some View {
        content
            .alert("Renommer", isPresented: Binding(get: { aRenommer != nil }, set: { if !$0 { aRenommer = nil } }), presenting: aRenommer) { cible in
                TextField("Nom", text: $saisie)
                Button("Renommer") { renommer(cible, saisie) }
                Button("Annuler", role: .cancel) {}
            } message: { cible in
                if let ext = extensionConservee(cible) { Text("L’extension « \(ext) » est conservée.") }
            }
            .confirmationDialog(
                "Supprimer « \(aSupprimer?.nom ?? "") » ?",
                isPresented: Binding(get: { aSupprimer != nil }, set: { if !$0 { aSupprimer = nil } }),
                titleVisibility: .visible,
                presenting: aSupprimer
            ) { cible in
                Button("Supprimer", role: .destructive) { supprimer(cible) }
                Button("Annuler", role: .cancel) {}
            } message: { cible in
                switch cible {
                case .fichier: Text("Il ira dans la corbeille de Survol, où tu pourras le récupérer depuis le site.")
                case .dossier: Text("Le dossier et tout ce qu’il contient iront dans la corbeille de Survol.")
                }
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
