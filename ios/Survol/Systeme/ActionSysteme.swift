import Observation
import SurvolKit
import SwiftUI

/// Ce que l'iPhone demande de l'extérieur de l'app. La valeur est aussi le `UIApplicationShortcutItemType` de `Info.plist`.
enum ActionSysteme: String, CaseIterable {
    case nouvelleTache, nouvelleNote, prochainCours
    case agenda, taches, minuteur
}

/// L'action en attente : posée par le système, faite dès que la barre d'onglets est là.
@Observable @MainActor
final class Demandes {
    static let partagees = Demandes()
    var action: ActionSysteme?
    /// Où aller. L'écran visé la prend et l'efface dès qu'il est là ; Plus l'ouvre s'il n'est pas dans la barre.
    var destination: Destination?
    /// Le jour de l'événement que montrait le widget.
    @ObservationIgnored fileprivate var jour: Jour?
    /// La tâche du rappel touché.
    @ObservationIgnored fileprivate var tache: Int?

    enum Destination: Equatable {
        case agenda(Jour), taches, minuteur
        case tache(Int)
        /// La note que l'app vient de créer : elle s'ouvre en écriture.
        case note(Note)

        var onglet: Onglet {
            switch self {
            case .agenda: .agenda
            case .taches, .tache: .taches
            case .note: .notes
            case .minuteur: .minuteur
            }
        }
    }

    /// `survol-widget://agenda?jour=2026-12-22`. Aucun schéma n'est déclaré : seul le widget peut ouvrir l'app par là.
    func recevoir(_ adresse: URL) {
        guard adresse.scheme == "survol-widget", let action = adresse.host().flatMap(ActionSysteme.init(rawValue:)) else { return }
        jour = URLComponents(url: adresse, resolvingAgainstBaseURL: false)?
            .queryItems?.first { $0.name == "jour" }?.value.flatMap { Jour($0) }
        self.action = action
    }

    func agenda(_ jour: Jour?) {
        self.jour = jour
        action = .agenda
    }

    func taches(_ tache: Int?) {
        self.tache = tache
        action = .taches
    }

    /// Ce qui est ouvert par-dessus se ferme. Faux si une saisie serait perdue, ou si une question attend sa réponse.
    static func degager() async -> Bool {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        guard let racine = scenes.flatMap(\.windows).first(where: \.isKeyWindow)?.rootViewController else { return true }
        var dessus = racine.presentedViewController
        guard dessus != nil else { return true }
        while let vue = dessus {
            if vue.isBeingDismissed { break }
            if vue.isModalInPresentation || vue is UIAlertController { return false }
            dessus = vue.presentedViewController
        }
        await withCheckedContinuation { suite in racine.dismiss(animated: true) { suite.resume() } }
        return true
    }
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
                Task { if await Demandes.degager() { faire(action) } }
            }
            // Un widget touché.
            .onOpenURL { adresse in
                Demandes.partagees.recevoir(adresse)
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
            .alert("Ensuite", isPresented: $cours) {
                Button("Voir l’agenda") { montrer(.agenda(Paris.jour(Date()))) }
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
        case .agenda:
            montrer(.agenda(Demandes.partagees.jour ?? Paris.jour(Date())))
            Demandes.partagees.jour = nil
        case .taches:
            montrer(Demandes.partagees.tache.map { .tache($0) } ?? .taches)
            Demandes.partagees.tache = nil
        case .minuteur: montrer(.minuteur)
        }
    }

    /// Un onglet absent de la barre s'ouvre depuis Plus : viser un onglet absent peut planter (`Barre`).
    private func montrer(_ destination: Demandes.Destination) {
        Demandes.partagees.destination = destination
        let onglet = destination.onglet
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
            let creee: Note = try await session.client.ecrire(
                .post, "/notes", NouvelleNote(title: choisi.isEmpty ? "Nouvelle note" : choisi, space: espaces.slug)
            )
            titre = ""
            montrer(.note(creee))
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
