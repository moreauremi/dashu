import CoreTransferable
import SurvolKit
import SwiftUI

/// Le menu de l'appui long d'une note, le même dans Notes et dans l'Accueil. En lecture seule : ouvrir et partager.
/// Supprimer ne demande rien, comme partout pour une note : « Annuler » la rend.
struct MenuNote: View {
    let note: ResumeNote
    let modele: ModeleNotes
    let ouvrir: () -> Void

    var body: some View {
        let titre = note.title.isEmpty ? "Sans titre" : note.title
        Button("Ouvrir", systemImage: "eye", action: ouvrir)
        if !modele.espaces.lectureSeule {
            Button(note.pinned ? "Désépingler" : "Épingler", systemImage: note.pinned ? "pin.slash" : "pin") {
                Task { await modele.epingler(note) }
            }
        }
        ShareLink(
            "Partager le texte", item: TexteDeNote(id: note.id, client: modele.session.client),
            subject: Text(titre), preview: SharePreview(titre)
        )
        if !modele.espaces.lectureSeule {
            Button("Supprimer", systemImage: "trash", role: .destructive) { Task { await modele.supprimer(note.id) } }.tint(Jeton.danger)
        }
    }
}

/// L'aperçu de l'appui long : la page de lecture, à taille fixe. L'extrait de la liste s'affiche d'abord ; le texte
/// gardé sur l'iPhone le remplace, et le réseau ne sert que s'il n'y est pas.
struct ApercuNote: View {
    let note: ResumeNote
    let client: ClientAPI

    @State private var blocs: [BlocNote]?

    var body: some View {
        LectureNote(
            titre: note.title,
            blocs: blocs ?? [BlocNote(id: 0, genre: .texte, texte: AttributedString(note.apercu))],
            ouvrirLien: { _ in },
            defilement: .constant(0)
        )
        .frame(width: 320, height: 380)
        .background(Jeton.carte)
        .task {
            let flux: AsyncThrowingStream<Lu<Note>, Error> = client.lire("/notes/\(note.id)", [:])
            // La première réponse suffit : la copie de l'iPhone, sinon le serveur.
            do {
                for try await lu in flux {
                    blocs = await ModeleNote.decouper(lu.valeur.body_md)
                    return
                }
            } catch {}
        }
    }
}

/// Le texte d'une note, lu seulement quand la feuille de partage le demande.
private struct TexteDeNote: Transferable {
    let id: Int
    let client: ClientAPI

    static var transferRepresentation: some TransferRepresentation {
        DataRepresentation(exportedContentType: .utf8PlainText) { note in Data(try await note.lire().utf8) }
    }

    /// Le plus récent ; hors connexion, la copie de l'iPhone.
    private func lire() async throws -> String {
        var texte: String?
        let flux: AsyncThrowingStream<Lu<Note>, Error> = client.lire("/notes/\(id)", [:])
        do {
            for try await lu in flux { texte = lu.valeur.body_md }
        } catch where texte != nil {}
        return texte ?? ""
    }
}
