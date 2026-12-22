import QuickLook
import SurvolKit
import SwiftUI

/// Chercher partout sans quitter l'écran : la loupe se déplie en champ, et les résultats couvrent l'écran pendant la
/// frappe. Il reste dessous, à la même hauteur : champ vide ou « Annuler », on le retrouve tel quel.
/// L'écran prête son modèle, et ses `Ouvertures` ouvrent ce qu'on trouve.
struct RecherchePartout: ViewModifier {
    let session: Session
    let espaces: EspaceActif
    @Bindable var modele: ModeleRecherche
    @Binding var evenement: Evenement?

    @State private var fichiers: OuvreurFichiers
    @State private var saisie = false

    init(session: Session, espaces: EspaceActif, modele: ModeleRecherche, evenement: Binding<Evenement?>) {
        self.session = session
        self.espaces = espaces
        self.modele = modele
        _evenement = evenement
        _fichiers = State(initialValue: OuvreurFichiers(session: session))
    }

    func body(content: Content) -> some View {
        let montre = modele.question.utile
        ZStack {
            content
                .accessibilityHidden(montre)
                .allowsHitTesting(!montre)
            if montre { resultats }
        }
        .loupe($modele.texte, ouverte: $saisie, invite: "Tâches, cours, notes, fichiers")
        .autocorrectionDisabled()
        .overlay(alignment: .bottom) {
            VStack(spacing: 0) {
                if let recu = fichiers.telechargement { BandeauTelechargement(fichier: recu) { fichiers.annuler() } }
                VueAvis(avis: $fichiers.avis)
            }
            .animation(.default, value: fichiers.avis?.id)
        }
        .quickLookPreview($fichiers.apercu)
        .task(id: Preparation(saisie: saisie, reveils: session.reveils)) { if saisie { await modele.preparer() } }
        .task(id: Demande(question: modele.question, reveils: session.reveils)) { await modele.chercher() }
    }

    private struct Preparation: Equatable {
        let saisie: Bool
        let reveils: Int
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
        // Sans zoom : la même tâche peut être dessous, et le système ne saurait pas de laquelle partir.
        NavigationLink(value: destination, label: contenu)
    }

    private func nomDeLEspace(_ slug: String) -> Espace? {
        espaces.slug == EspaceActif.ensemble ? espaces.espace(slug) : nil
    }

    // MARK: Rien à montrer

    @ViewBuilder
    private var sansResultat: some View {
        if modele.attend {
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
