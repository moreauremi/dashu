import Observation
import SurvolKit
import SwiftUI

/// Ce que l'iPhone demande de l'extérieur de l'app. La valeur est aussi le `UIApplicationShortcutItemType` de `Info.plist`.
enum ActionSysteme: String, CaseIterable {
    case nouvelleTache, nouvelleNote, prochainCours
    case agenda, taches
}

/// L'action en attente : posée par le système, faite dès que la barre d'onglets est là.
@Observable @MainActor
final class Demandes {
    static let partagees = Demandes()
    var action: ActionSysteme?
}

extension View {
    /// Fait les actions du système par-dessus la barre d'onglets.
    func actionsDuSysteme(session: Session, espaces: EspaceActif, barre: Binding<Barre>) -> some View {
        modifier(ActionsDuSysteme(session: session, espaces: espaces, barre: barre))
    }
}

private struct ActionsDuSysteme: ViewModifier {
    let session: Session
    let espaces: EspaceActif
    @Binding var barre: Barre

    @State private var ajout = false
    @State private var modele: ModeleTaches?
    @State private var note = false
    @State private var titre = ""
    @State private var erreur: String?
    @State private var cours = false
    @State private var phrase = ""

    func body(content: Content) -> some View {
        content
            .onChange(of: Demandes.partagees.action, initial: true) { _, action in
                guard let action else { return }
                Demandes.partagees.action = nil
                faire(action)
            }
            // Un widget touché. Aucun schéma n'est déclaré : seul le widget peut ouvrir l'app par là.
            .onOpenURL { adresse in
                guard adresse.scheme == "survol-widget" else { return }
                Demandes.partagees.action = adresse.host().flatMap(ActionSysteme.init(rawValue:))
            }
            .sheet(isPresented: $ajout, onDismiss: apresAjout) {
                if let modele { FeuilleNouvelleTache(modele: modele, espaces: espaces) }
            }
            .alert("Nouvelle note", isPresented: $note) {
                TextField("Titre", text: $titre)
                Button("Annuler", role: .cancel) { titre = "" }
                Button("Créer") { Task { await creerLaNote() } }
            } message: {
                if let erreur { Text(erreur) }
            }
            .alert("Prochain cours", isPresented: $cours) {
                Button("Voir l’agenda") { montrer(.agenda) }
                Button("OK", role: .cancel) {}
            } message: {
                Text(phrase)
            }
    }

    private func faire(_ action: ActionSysteme) {
        switch action {
        case .nouvelleTache:
            modele = ModeleTaches(session: session, espaces: espaces)
            ajout = true
        case .nouvelleNote:
            erreur = nil
            note = true
        case .prochainCours:
            Task { await direLeProchainCours() }
        case .agenda: montrer(.agenda)
        case .taches: montrer(.taches)
        }
    }

    /// Un onglet absent de la barre s'ouvre depuis Plus : viser un onglet absent peut planter (`Barre`).
    private func montrer(_ onglet: Onglet) {
        barre.selection = barre.onglets.contains(onglet) ? onglet : .plus
    }

    private func apresAjout() {
        // `creer` range la tâche dans son modèle : vide, la feuille a été fermée sans rien ajouter.
        let ajoutee = modele?.taches.isEmpty == false
        modele = nil
        guard ajoutee else { return }
        montrer(.taches)
        Task { await session.reveiller() }
    }

    private func creerLaNote() async {
        let choisi = titre.trimmingCharacters(in: .whitespacesAndNewlines)
        do {
            let _: Note = try await session.client.ecrire(
                .post, "/notes", NouvelleNote(title: choisi.isEmpty ? "Nouvelle note" : choisi, space: espaces.slug)
            )
            titre = ""
            montrer(.notes)
            await session.reveiller()
        } catch {
            session.noter(error)
            guard session.etat == .connectee else { return }
            // Le titre tapé reste.
            erreur = ((error as? ErreurSurvol) ?? .illisible).phrase
            note = true
        }
    }

    private func direLeProchainCours() async {
        do {
            phrase = try await session.client.phraseDuProchainCours()
        } catch {
            session.noter(error)
            phrase = ((error as? ErreurSurvol) ?? .illisible).phrase
        }
        if session.etat == .connectee { cours = true }
    }
}
