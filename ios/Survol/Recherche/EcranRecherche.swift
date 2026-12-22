import QuickLook
import SurvolKit
import SwiftUI

/// Le bouton qui ouvre la recherche, avec son écran : `BoutonRecherche(session:espaces:)` suffit, dans une barre
/// d'outils comme dans une liste. Un écran qui a déjà ses modèles les prête : un geste fait ici s'y voit aussitôt.
struct BoutonRecherche: View {
    let session: Session
    let espaces: EspaceActif
    var taches: ModeleTaches?
    var agenda: ModeleAgenda?
    /// En noir dans une barre d'outils ; l'accent sinon.
    var teinte: Color?
    @State private var ouverte = false

    var body: some View {
        Button("Rechercher", systemImage: "magnifyingglass") { ouverte = true }
            .tint(teinte)
            .fullScreenCover(isPresented: $ouverte) {
                EcranRecherche(session: session, espaces: espaces, taches: taches, agenda: agenda)
            }
    }
}

/// Chercher dans les tâches, les événements, les notes et les fichiers, et ouvrir directement ce qu'on trouve.
struct EcranRecherche: View {
    let session: Session
    let espaces: EspaceActif

    @State private var modele: ModeleRecherche
    @State private var notesOuvertes: ModeleNotes
    @State private var fichiers: OuvreurFichiers
    @State private var saisie = true
    @State private var evenement: Evenement?
    @Namespace private var espaceDeNoms
    @Environment(\.dismiss) private var fermer

    init(session: Session, espaces: EspaceActif, taches: ModeleTaches?, agenda: ModeleAgenda?) {
        self.session = session
        self.espaces = espaces
        let modele = ModeleRecherche(session: session, espaces: espaces, taches: taches, agenda: agenda)
        let notes = ModeleNotes(session: session, espaces: espaces)
        notes.change = { [weak modele] in await modele?.chercher() }
        _modele = State(initialValue: modele)
        _notesOuvertes = State(initialValue: notes)
        _fichiers = State(initialValue: OuvreurFichiers(session: session))
    }

    var body: some View {
        NavigationStack {
            resultats
                .navigationTitle("Rechercher")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) { Button(role: .close) { fermer() }.tint(Jeton.texte) }
                }
                .searchable(text: $modele.texte, isPresented: $saisie, prompt: "Tâches, cours, notes, fichiers")
                .autocorrectionDisabled()
                .modifier(Ouvertures(
                    session: session,
                    espaces: espaces,
                    taches: modele.taches,
                    agenda: modele.agenda,
                    notes: notesOuvertes,
                    evenement: $evenement,
                    espaceDeNoms: espaceDeNoms
                ))
        }
        .overlay(alignment: .bottom) {
            VStack(spacing: 0) {
                if let recu = fichiers.telechargement { BandeauTelechargement(fichier: recu) { fichiers.annuler() } }
                AvisReunis(taches: modele.taches, agenda: modele.agenda, notes: notesOuvertes, fichiers: fichiers)
            }
        }
        .quickLookPreview($fichiers.apercu)
        .task(id: session.reveils) { await modele.preparer() }
        .task(id: Demande(question: modele.question, reveils: session.reveils)) { await modele.chercher() }
        .sensoryFeedback(.success, trigger: modele.taches.terminees)
    }

    private struct Demande: Equatable {
        let question: ModeleRecherche.Question
        let reveils: Int
    }

    private var resultats: some View {
        let taches = modele.tachesTrouvees
        let evenements = modele.evenementsTrouves
        let vide = taches.isEmpty && evenements.isEmpty && modele.notes.isEmpty && modele.fichiers.isEmpty
        let aujourdhui = Paris.jour(Date())
        return List {
            groupe("Tâches", taches) { ligne($0, aujourdhui) }
            groupe("Événements", evenements) { trouve in
                CarteCours(
                    evenement: trouve,
                    espaces: espaces,
                    jour: trouve.start.jour.relatif(a: aujourdhui)
                ) { evenement = trouve }
                    .matchedTransitionSource(id: trouve.id, in: espaceDeNoms)
            }
            groupe("Notes", modele.notes) { note in
                lien(.note(note)) {
                    LigneNoteRecente(note: note, espace: nomDeLEspace(note.space), aujourdhui: aujourdhui, extrait: note.apercu)
                }
            }
            groupe("Fichiers", modele.fichiers) { fichier in
                Button { fichiers.ouvrir(fichier) } label: {
                    LigneFichierTrouve(fichier: fichier, espace: nomDeLEspace(fichier.space))
                }
                .accessibilityHint("Ouvre un aperçu")
            }
            if !vide, let erreur = modele.erreur {
                Section { LigneEchec(erreur: erreur, reessayer: rechercher) }
            }
        }
        .accessibilityIdentifier("ecran-recherche")
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .scrollDismissesKeyboard(.immediately)
        .frame(maxWidth: 700)
        .frame(maxWidth: .infinity)
        .background(Jeton.fond)
        .overlay { if vide { sansResultat } }
        .safeAreaBar(edge: .top) {
            if modele.horsLigne {
                Label("Hors connexion : seul ce qui est déjà sur ton iPhone se cherche, sans les fichiers.", systemImage: "wifi.slash")
                    .font(.footnote)
                    .foregroundStyle(Jeton.texte2)
                    .padding(.horizontal)
                    .padding(.bottom, 8)
            }
        }
    }

    // MARK: Les groupes

    @ViewBuilder
    private func groupe<Element: Identifiable, Ligne: View>(
        _ titre: String,
        _ elements: [Element],
        @ViewBuilder ligne: @escaping (Element) -> Ligne
    ) -> some View {
        if !elements.isEmpty {
            Section {
                ForEach(elements) { ligne($0).listRowBackground(Jeton.carte) }
            } header: {
                EnTete(titre: titre)
            } footer: {
                if elements.count == ModeleRecherche.plafond {
                    Text("Les \(ModeleRecherche.plafond) premiers résultats. Ajoute un mot pour préciser.")
                }
            }
        }
    }

    private func ligne(_ tache: Tache, _ aujourdhui: Jour) -> some View {
        lien(.tache(tache.id)) {
            LigneTache(
                tache: tache,
                espace: nomDeLEspace(tache.space),
                aujourdhui: aujourdhui,
                cocher: espaces.lectureSeule ? nil : { modele.taches.basculer(tache.id) }
            )
        }
        .navigationLinkIndicatorVisibility(.hidden)
        .listRowInsets(EdgeInsets(top: 12, leading: 6, bottom: 12, trailing: 16))
    }

    private func lien(_ destination: Destination, @ViewBuilder contenu: () -> some View) -> some View {
        NavigationLink(value: destination, label: contenu)
            .matchedTransitionSource(id: destination.source, in: espaceDeNoms)
    }

    private func nomDeLEspace(_ slug: String) -> Espace? {
        espaces.slug == EspaceActif.ensemble ? espaces.espace(slug) : nil
    }

    // MARK: Rien à montrer

    @ViewBuilder
    private var sansResultat: some View {
        if !modele.question.utile {
            ContentUnavailableView("Que cherches-tu ?", systemImage: "magnifyingglass", description: Text(portee))
        } else if modele.attend {
            ProgressView()
                .modifier(ApresUnDelai(millisecondes: 400))
                .accessibilityLabel("Recherche en cours")
        } else if let erreur = modele.erreur {
            ContentUnavailableView {
                Label("La recherche n’a pas abouti", systemImage: "wifi.exclamationmark")
            } description: {
                Text(erreur.phrase)
            } actions: {
                Button("Réessayer", action: rechercher).buttonStyle(.glassProminent)
            }
        } else {
            ContentUnavailableView.search(text: modele.texte)
        }
    }

    private var portee: String {
        let ou = espaces.slug == EspaceActif.ensemble ? "tous tes espaces" : "l’espace « \(espaces.choisi?.name ?? espaces.slug) »"
        return "Dans \(ou) : les tâches, les notes, les fichiers, et l’agenda du mois dernier au mois prochain."
    }

    private func rechercher() { Task { await modele.chercher() } }
}

private struct LigneFichierTrouve: View {
    let fichier: Fichier
    let espace: Espace?

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: TypeFichier(mime: fichier.mime).symbole)
                .font(.title3)
                .foregroundStyle(Jeton.texte2)
                .frame(minWidth: 32)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                Text(fichier.name).foregroundStyle(Jeton.texte)
                HStack(spacing: 6) {
                    if let espace {
                        PointEspace(couleur: espace.color)
                        Text(espace.name)
                        Text("·").accessibilityHidden(true)
                    }
                    Text(fichier.size.enOctets)
                }
                .font(.footnote)
                .foregroundStyle(Jeton.texte2)
            }
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .combine)
    }
}
