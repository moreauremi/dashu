import SurvolKit
import SwiftUI

/// Les notes : la liste, puis la note. Une pile sur un écran étroit, deux colonnes sur un iPhone Duo ouvert.
struct EcranNotes: View {
    let espaces: EspaceActif
    private let session: Session
    @State private var modele: ModeleNotes
    @State private var cherche = false
    @Environment(\.teinte) private var teinte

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
                .choixEspace(espaces)
                .toolbar(removing: .sidebarToggle)
        } detail: {
            // La pile donne à chaque note sa propre apparition : sans elle, sur un écran étroit, le chargement
            // de la deuxième note ouverte est annulé et ne repart pas.
            NavigationStack {
                if let prise = modele.prise {
                    EcranNouvellePage(prise: prise, modele: modele).id(prise.cle)
                } else if let ouverte = modele.ouverte {
                    EcranNote(note: ouverte, espaces: espaces, reveils: session.reveils) { await modele.supprimer(ouverte.id) }
                        .id(ouverte.id)
                } else {
                    ContentUnavailableView("Choisis une note", systemImage: "text.book.closed")
                }
            }
        }
        .navigationSplitViewStyle(.balanced)
        .overlay(alignment: .bottom) { VueAvis(avis: $modele.avis) }
        .onAppear { modele.montrerLaCopie() }
        .onChange(of: Demandes.partagees.destination, initial: true) { _, destination in
            guard destination == .nouvelleNote else { return }
            Demandes.partagees.destination = nil
            Task {
                // Au lancement, le compte peut ne pas être encore connu : sans lui, le texte n'aurait pas de propriétaire.
                if espaces.moi == nil { await espaces.charger() }
                modele.prendre()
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
        List(selection: Binding(get: { modele.selection }, set: { modele.ouvrir($0) })) {
            if modele.charge {
                ForEach(0..<3, id: \.self) { LigneFactice().selectionDisabled().modifier(ApresUnDelai(millisecondes: 150)).id("fantome-\($0)") }
            } else {
                if modele.recherche.isEmpty { enAttente }
                section("Épinglées", modele.epinglees)
                if modele.recherche.isEmpty {
                    ForEach(PeriodeNote.ranger(modele.autres, aujourdhui: aujourdhui)) { section($0.periode.titre(aujourdhui), $0.notes) }
                } else {
                    // Une recherche garde son ordre : ce que le serveur ajoute vient à la suite.
                    section("Résultats", modele.autres)
                }
            }
        }
        .listStyle(.insetGrouped)
        .accessibilityIdentifier("ecran-notes")
        .scrollContentBackground(.hidden)
        .background(Jeton.fond)
        // La dernière ligne remonte au-dessus du bouton « + ».
        .contentMargins(.bottom, 88, for: .scrollContent)
        .refreshable { await modele.charger() }
        .loupe($modele.recherche, ouverte: $cherche, invite: "Rechercher dans les notes")
        .overlay { vide }
        .bandeauHorsLigne(modele.horsLigne)
        .overlay(alignment: .bottomTrailing) {
            if !espaces.lectureSeule {
                BoutonPlus(titre: "Nouvelle note") { modele.prendre() }.padding()
            }
        }
    }

    private var aujourdhui: Jour { Paris.jour(Date()) }

    @ViewBuilder
    private var enAttente: some View {
        if !modele.enAttente.isEmpty {
            Section(entete: "Pas encore envoyées") {
                ForEach(modele.enAttente, id: \.cle) { brouillon in
                    LigneEnAttente(brouillon: brouillon) { modele.prendre(brouillon) }.selectionDisabled()
                }
            }
        }
    }

    @ViewBuilder
    private func section(_ nom: String, _ notes: [ResumeNote]) -> some View {
        if !notes.isEmpty {
            Section {
                ForEach(notes) { note in
                    LigneNote(
                        note: note, espace: espaces.slug == EspaceActif.ensemble ? espaces.espace(note.space) : nil,
                        aujourdhui: aujourdhui
                    )
                        .tag(note.id)
                        .contextMenu {
                            MenuNote(note: note, modele: modele) { modele.ouvrir(note.id) }
                        } preview: {
                            ApercuNote(note: note, client: session.client)
                        }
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
                                .tint(teinte)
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
        if !modele.charge, modele.epinglees.isEmpty, modele.autres.isEmpty, modele.enAttente.isEmpty || !modele.recherche.isEmpty {
            if let erreur = modele.erreur {
                ContentUnavailableView {
                    Label("Notes indisponibles", systemImage: "exclamationmark.triangle")
                } description: {
                    Text(erreur)
                } actions: {
                    Button("Réessayer") { Task { await modele.charger() } }.buttonStyle(.plein)
                }
            } else if modele.attend {
                AttenteDiscrete()
            } else if !modele.recherche.isEmpty {
                ContentUnavailableView.search(text: modele.recherche)
            } else {
                ContentUnavailableView {
                    Label("Aucune note", systemImage: "text.book.closed")
                } description: {
                    Text("Écris ta première note, ou crée-en une pour ton équipe.")
                } actions: {
                    if !espaces.lectureSeule { Button("Nouvelle note") { modele.prendre() } }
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
        // Sans marque de Markdown, rien à retirer : l'analyse coûte, et la liste défile.
        guard texte.contains(where: { "*_`[]<>\\~&!".contains($0) }) else { return texte }
        let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        return (try? AttributedString(markdown: texte, options: options)).map { String($0.characters) } ?? texte
    }
}

private extension PeriodeNote {
    /// « 7 derniers jours », « Décembre », « Novembre 2025 ».
    func titre(_ aujourdhui: Jour) -> String {
        switch self {
        case .aujourdhui: return "Aujourd’hui"
        case .hier: return "Hier"
        case .septJours: return "7 derniers jours"
        case .trenteJours: return "30 derniers jours"
        case .mois(let annee, let mois):
            guard let premier = Jour(annee: annee, mois: mois, jour: 1) else { return "Plus tôt" }
            let nom = premier.nomDuMois.prefix(1).uppercased() + premier.nomDuMois.dropFirst()
            return annee == aujourdhui.annee ? nom : "\(nom) \(annee)"
        }
    }
}

private struct LigneNote: View {
    let note: ResumeNote
    /// Dans la vue d'ensemble seulement : l'espace de la note.
    let espace: Espace?
    let aujourdhui: Jour
    @Environment(\.dynamicTypeSize) private var tailleDuTexte

    /// L'heure aujourd'hui et hier, le jour dans la semaine, puis la date : la section dit déjà le reste.
    private var quand: String {
        let jour = note.updated_at.jour
        switch jour.jours(jusqua: aujourdhui) {
        case ...1: return note.updated_at.heure.description
        case ...6: return jour.nomDuJour.prefix(1).uppercased() + jour.nomDuJour.dropFirst()
        default: return jour.relatif(a: aujourdhui)
        }
    }

    var body: some View {
        let apercu = note.apercu
        VStack(alignment: .leading, spacing: 2) {
            Text(note.title.isEmpty ? "Sans titre" : note.title)
                .font(.headline)
                .foregroundStyle(note.title.isEmpty ? Jeton.texte2 : Jeton.texte)
                .lineLimit(tailleDuTexte.isAccessibilitySize ? 3 : 1)
            Text("\(Text(quand).foregroundStyle(Jeton.texte).monospacedDigit())  \(apercu)")
                .font(.subheadline)
                .foregroundStyle(Jeton.texte2)
                .lineLimit(2)
            if let espace {
                HStack(spacing: 6) {
                    PointEspace(couleur: espace.color)
                    Text(espace.name)
                }
                .font(.footnote)
                .foregroundStyle(Jeton.texte2)
            }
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
