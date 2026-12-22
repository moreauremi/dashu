import SurvolKit
import SwiftUI

/// Une note ouverte depuis l'Accueil ou la recherche : le même écran que dans Notes.
struct NoteOuverte: View {
    let resume: ResumeNote
    let modele: ModeleNotes
    let espaces: EspaceActif
    let reveils: Int
    /// Reste affichée pendant que l'écran s'en va, une fois la note fermée ou supprimée.
    @State private var derniere: ModeleNote?
    @Environment(\.dismiss) private var fermer

    var body: some View {
        ZStack {
            Jeton.fond.ignoresSafeArea()
            if let note = modele.ouverte ?? derniere {
                EcranNote(note: note, espaces: espaces, reveils: reveils) {
                    fermer()
                    await modele.supprimer(note.id)
                }
                .id(note.id)
            }
        }
        .navigationBarTitleDisplayMode(.inline)
        .onChange(of: modele.ouverte?.id, initial: true) { if let ouverte = modele.ouverte { derniere = ouverte } }
        .onAppear { modele.ouvrir(resume) }
        .onDisappear { Task { await modele.fermer() } }
    }
}
