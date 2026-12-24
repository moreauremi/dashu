import SurvolKit
import SwiftUI

/// Une note ouverte depuis l'Accueil, l'Agenda ou la recherche : le même écran que dans Notes.
struct NoteOuverte: View {
    /// Absent : la page que `modele.prendre` vient d'ouvrir.
    let resume: ResumeNote?
    let modele: ModeleNotes
    let espaces: EspaceActif
    let reveils: Int
    /// Reste affichée pendant que l'écran s'en va, une fois la note fermée ou supprimée.
    @State private var derniere: ModeleNote?
    @Environment(\.dismiss) private var fermer

    var body: some View {
        ZStack {
            Jeton.fond.ignoresSafeArea()
            if let prise = modele.prise {
                EcranNouvellePage(prise: prise, modele: modele).id(prise.cle)
            } else if let note = modele.ouverte ?? derniere {
                EcranNote(note: note, espaces: espaces, reveils: reveils) {
                    fermer()
                    await modele.supprimer(note.id)
                }
                .id(note.id)
            }
        }
        .navigationBarTitleDisplayMode(.inline)
        .onChange(of: modele.ouverte?.id, initial: true) { if let ouverte = modele.ouverte { derniere = ouverte } }
        // « OK » sans réseau, ou une page vidée : il n'y a pas de note à montrer.
        .onChange(of: modele.prise == nil) { _, finie in if finie, modele.ouverte == nil { fermer() } }
        .onAppear { if let resume { modele.ouvrir(resume) } }
        .onDisappear { Task { await modele.fermer() } }
    }
}
