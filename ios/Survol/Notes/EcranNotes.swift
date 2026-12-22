import SurvolKit
import SwiftUI

/// Les notes : la liste, puis la note. Une pile sur un écran étroit, deux colonnes sur un iPhone Duo ouvert.
struct EcranNotes: View {
    let espaces: EspaceActif
    private let session: Session
    @State private var modele: ModeleNotes
    @State private var nouvelle = false
    @State private var titre = ""

    init(session: Session, espaces: EspaceActif) {
        self.session = session
        self.espaces = espaces
        _modele = State(initialValue: ModeleNotes(session: session, espaces: espaces))
    }

    var body: some View {
        NavigationSplitView {
            liste
                .navigationTitle("Notes")
                // Sous les coins arrondis du clavier.
                .containerBackground(Jeton.fond, for: .navigation)
                .containerBackground(Jeton.fond, for: .navigationSplitView)
                .toolbar {
                    // Avant `choixEspace` : la loupe se range à sa droite, à part.
                    ToolbarSpacer(.fixed, placement: .topBarTrailing)
                    DefaultToolbarItem(kind: .search, placement: .topBarTrailing)
                }
                .choixEspace(espaces)
                .toolbar(removing: .sidebarToggle)
        } detail: {
            // La pile donne à chaque note sa propre apparition : sans elle, sur un écran étroit, le chargement
            // de la deuxième note ouverte est annulé et ne repart pas.
            NavigationStack {
                if let ouverte = modele.ouverte {
                    EcranNote(note: ouverte, espaces: espaces, reveils: session.reveils) { await modele.supprimer(ouverte.id) }
                        .id(ouverte.id)
                } else {
                    ContentUnavailableView("Choisis une note", systemImage: "text.book.closed")
                }
            }
        }
        .navigationSplitViewStyle(.balanced)
        .overlay(alignment: .bottom) { VueAvis(avis: $modele.avis) }
        .animation(.default, value: modele.avis?.id)
        .alert("Nouvelle note", isPresented: $nouvelle) {
            TextField("Titre", text: $titre)
            Button("Annuler", role: .cancel) { titre = "" }
            Button("Créer") {
                let choisi = titre.trimmingCharacters(in: .whitespacesAndNewlines)
                titre = ""
                Task { await modele.creer(choisi.isEmpty ? "Nouvelle note" : choisi) }
            }
        }
        .task(id: Demande(espace: espaces.slug, recherche: modele.recherche, reveils: session.reveils, compte: espaces.moi?.id)) {
            // La frappe d'une recherche : une demande quand elle s'arrête.
            if !modele.recherche.isEmpty { try? await Task.sleep(for: .milliseconds(250)) }
            guard !Task.isCancelled else { return }
            await modele.charger()
            guard !modele.horsLigne, modele.recherche.isEmpty else { return }
            await modele.envoyerLesBrouillons()
            await modele.preparerLeHorsLigne()
        }
    }

    private struct Demande: Equatable {
        let espace: String
        let recherche: String
        let reveils: Int
        /// Les brouillons ne partent qu'une fois le compte connu.
        let compte: Int?
    }

    private var liste: some View {
        List(selection: Binding(get: { modele.ouverte?.id }, set: { modele.ouvrir($0) })) {
            if modele.charge {
                ForEach(0..<3, id: \.self) { _ in LigneFactice().selectionDisabled() }
            } else {
                section("Épinglées", modele.epinglees)
                section("Toutes les notes", modele.autres)
            }
        }
        .listStyle(.insetGrouped)
        .accessibilityIdentifier("ecran-notes")
        .scrollContentBackground(.hidden)
        .background(Jeton.fond)
        .refreshable { await modele.charger() }
        .searchable(text: $modele.recherche, prompt: "Rechercher dans les notes")
        .searchToolbarBehavior(.minimize)
        .overlay { vide }
        .safeAreaInset(edge: .top) { if modele.horsLigne { BandeauHorsLigne().padding(.top, 4) } }
        .overlay(alignment: .bottomTrailing) {
            if !espaces.lectureSeule, !modele.horsLigne {
                BoutonPlus(titre: "Nouvelle note") { nouvelle = true }.padding()
            }
        }
    }

    @ViewBuilder
    private func section(_ nom: String, _ notes: [ResumeNote]) -> some View {
        if !notes.isEmpty {
            Section {
                ForEach(notes) { note in
                    LigneNote(note: note, espace: espaces.slug == EspaceActif.ensemble ? espaces.espace(note.space) : nil)
                        .tag(note.id)
                        .swipeActions(edge: .trailing) {
                            if !espaces.lectureSeule {
                                Button("Supprimer", systemImage: "trash", role: .destructive) {
                                    Task { await modele.supprimer(note.id) }
                                }
                            }
                        }
                        .swipeActions(edge: .leading) {
                            if !espaces.lectureSeule {
                                Button(note.pinned ? "Désépingler" : "Épingler", systemImage: note.pinned ? "pin.slash" : "pin") {
                                    Task { await modele.epingler(note) }
                                }
                                .tint(.accentColor)
                            }
                        }
                }
            } header: {
                EnTete(titre: nom)
            }
        }
    }

    @ViewBuilder
    private var vide: some View {
        if !modele.charge, modele.epinglees.isEmpty, modele.autres.isEmpty {
            if let erreur = modele.erreur {
                ContentUnavailableView {
                    Label("Notes indisponibles", systemImage: "exclamationmark.triangle")
                } description: {
                    Text(erreur)
                } actions: {
                    Button("Réessayer") { Task { await modele.charger() } }
                }
            } else if !modele.recherche.isEmpty {
                ContentUnavailableView.search(text: modele.recherche)
            } else {
                ContentUnavailableView {
                    Label("Aucune note", systemImage: "text.book.closed")
                } description: {
                    Text("Écris ta première note, ou crée-en une pour ton équipe.")
                } actions: {
                    if !espaces.lectureSeule { Button("Nouvelle note") { nouvelle = true } }
                }
            }
        }
    }
}

extension ResumeNote {
    /// L'extrait du serveur, sans le titre qu'il répète souvent ni les marques du Markdown.
    var apercu: String {
        var texte = excerpt
        if !title.isEmpty, texte.hasPrefix(title) { texte.removeFirst(title.count) }
        texte = texte.trimmingCharacters(in: .whitespacesAndNewlines)
        let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        return (try? AttributedString(markdown: texte, options: options)).map { String($0.characters) } ?? texte
    }
}

private struct LigneNote: View {
    let note: ResumeNote
    /// Dans la vue d'ensemble seulement : l'espace de la note.
    let espace: Espace?

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(note.title.isEmpty ? "Sans titre" : note.title)
                .font(.headline)
                .foregroundStyle(note.title.isEmpty ? Jeton.texte2 : Jeton.texte)
                .lineLimit(2)
            if !note.apercu.isEmpty {
                Text(note.apercu).font(.subheadline).foregroundStyle(Jeton.texte2).lineLimit(2)
            }
            HStack(spacing: 6) {
                if let espace {
                    PointEspace(couleur: espace.color)
                    Text(espace.name)
                    Text("·").accessibilityHidden(true)
                }
                Text(note.updated_at.jour.relatif(a: Paris.jour(Date())))
            }
            .font(.footnote)
            .foregroundStyle(Jeton.texte2)
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .combine)
    }
}

private struct LigneFactice: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("Le titre d’une note").font(.headline)
            Text("Le début de son texte, sur une ligne").font(.subheadline)
        }
        .padding(.vertical, 4)
        .redacted(reason: .placeholder)
        .accessibilityHidden(true)
    }
}
