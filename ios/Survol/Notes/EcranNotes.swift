import SurvolKit
import SwiftUI
import UIKit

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
                .toolbar {
                    ToolbarItem(placement: .topBarTrailing) {
                        Button("Nouvelle note", systemImage: "square.and.pencil") { nouvelle = true }
                            .disabled(espaces.lectureSeule || modele.horsLigne)
                    }
                }
                .choixEspace(espaces)
        } detail: {
            if let ouverte = modele.ouverte {
                EcranNote(note: ouverte, espaces: espaces, reveils: session.reveils) { await modele.supprimer(ouverte.id) }
                    .id(ouverte.id)
            } else {
                ContentUnavailableView("Choisis une note", systemImage: "note.text")
            }
        }
        .alert("Nouvelle note", isPresented: $nouvelle) {
            TextField("Titre", text: $titre)
            Button("Annuler", role: .cancel) { titre = "" }
            Button("Créer") {
                let choisi = titre.trimmingCharacters(in: .whitespacesAndNewlines)
                titre = ""
                Task { await modele.creer(choisi.isEmpty ? "Nouvelle note" : choisi) }
            }
        }
        .alert(
            modele.annonce ?? "",
            isPresented: Binding(get: { modele.annonce != nil }, set: { if !$0 { modele.annonce = nil } })
        ) { Button("OK") {} }
        .task(id: Demande(espace: espaces.slug, recherche: modele.recherche, reveils: session.reveils)) {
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
        .safeAreaInset(edge: .bottom) { if modele.supprimee != nil { annulation } }
        .task(id: modele.supprimee) {
            guard modele.supprimee != nil else { return }
            AccessibilityNotification.Announcement("Note supprimée. Annuler disponible.").post()
            try? await Task.sleep(for: .seconds(UIAccessibility.isVoiceOverRunning ? 10 : 5))
            if !Task.isCancelled { modele.oublierLaSuppression() }
        }
    }

    @ViewBuilder
    private func section(_ nom: String, _ notes: [ResumeNote]) -> some View {
        if !notes.isEmpty {
            Section(nom) {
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
                    Label("Aucune note", systemImage: "note.text")
                } description: {
                    Text("Écris ta première note, ou crée-en une pour ton équipe.")
                } actions: {
                    if !espaces.lectureSeule { Button("Nouvelle note") { nouvelle = true } }
                }
            }
        }
    }

    private var annulation: some View {
        HStack(spacing: 16) {
            Text("Note supprimée")
            Button("Annuler") { Task { await modele.annulerLaSuppression() } }
                .fontWeight(.semibold)
                .frame(minHeight: 44)
        }
        .padding(.horizontal, 20)
        .glassEffect(.regular, in: .capsule)
        .padding(.bottom, 8)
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
            if !note.excerpt.isEmpty {
                Text(note.excerpt).font(.subheadline).foregroundStyle(Jeton.texte2).lineLimit(2)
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
