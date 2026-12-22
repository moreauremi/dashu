import SurvolKit
import SwiftUI

/// Ce que l'Accueil et la recherche ouvrent par-dessus leur liste. Un événement s'ouvre en feuille, comme dans l'Agenda.
enum Destination: Hashable {
    case tache(Int)
    case note(ResumeNote)
    case fichier(Fichier)

    /// L'identifiant du zoom, le même sur la ligne et sur l'écran ouvert.
    var source: String {
        switch self {
        case .tache(let id): "tache-\(id)"
        case .note(let note): "note-\(note.id)"
        case .fichier(let fichier): "fichier-\(fichier.id)"
        }
    }
}

/// À poser sur la racine d'un `NavigationStack`.
struct Ouvertures: ViewModifier {
    let session: Session
    let espaces: EspaceActif
    let taches: ModeleTaches
    let agenda: ModeleAgenda
    @Binding var evenement: Evenement?
    let espaceDeNoms: Namespace.ID

    func body(content: Content) -> some View {
        content
            .navigationDestination(for: Destination.self) { destination in
                ecran(destination).navigationTransition(.zoom(sourceID: destination.source, in: espaceDeNoms))
            }
            .sheet(item: $evenement) { ouvert in
                FicheEvenement(modele: agenda, espaces: espaces, evenement: ouvert) { evenement = nil }
                    // Une feuille passe devant l'écran neutre de l'app : elle a le sien (exigence 23).
                    .ecranNeutreHorsActif()
                    .navigationTransition(.zoom(sourceID: ouvert.id, in: espaceDeNoms))
            }
    }

    @ViewBuilder
    private func ecran(_ destination: Destination) -> some View {
        switch destination {
        case .tache(let id):
            TacheOuverte(id: id, modele: taches, espaces: espaces)
        case .note(let note):
            // Lot N : remplacer par l'écran d'une note (session, espaces, note.id).
            ApercuProvisoire(titre: note.title.isEmpty ? "Sans titre" : note.title, texte: note.excerpt, symbole: "note.text")
        case .fichier(let fichier):
            // Lot F : remplacer par l'aperçu d'un fichier (session, fichier).
            ApercuProvisoire(
                titre: fichier.name,
                texte: Int64(fichier.size).formatted(.byteCount(style: .file)),
                symbole: "doc"
            )
        }
    }
}

/// La fiche de Tâches, ouverte depuis une autre liste : la suppression y demande la même confirmation.
private struct TacheOuverte: View {
    let id: Int
    let modele: ModeleTaches
    let espaces: EspaceActif

    @State private var confirmation = false
    @State private var supprimee = false
    @Environment(\.dismiss) private var fermer

    var body: some View {
        if let tache = modele.tache(id) {
            FicheTache(tache: tache, modele: modele, espaces: espaces) { confirmation = true }
                .confirmationDialog("Supprimer cette tâche ?", isPresented: $confirmation, titleVisibility: .visible) {
                    Button("Supprimer", role: .destructive) {
                        supprimee = true
                        fermer()
                    }
                    Button("Annuler", role: .cancel) {}
                } message: {
                    Text("« \(tache.title) » sera supprimée pour de bon.")
                }
                // Une fois l'écran parti : sinon il se viderait pendant sa fermeture.
                .onDisappear { if supprimee { modele.supprimer(id) } }
        } else {
            ContentUnavailableView("Cette tâche n’existe plus", systemImage: "checklist")
        }
    }
}

/// Tient la place d'un écran d'un autre lot.
private struct ApercuProvisoire: View {
    let titre: String
    let texte: String
    let symbole: String

    var body: some View {
        ContentUnavailableView(titre, systemImage: symbole, description: Text(texte))
            .background(Jeton.fond)
            .navigationBarTitleDisplayMode(.inline)
    }
}
