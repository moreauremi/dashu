import SurvolKit
import SwiftUI

extension ModeleNotes {
    /// « Réseaux · 8 janvier », dans l'espace du cours, ouverte en écriture. Une seule note par cours et par jour : la
    /// deuxième fois, on la retrouve. Rend de quoi l'ouvrir dans la pile de l'écran ; rien si ça n'a pas marché, et l'avis le dit.
    func prendreUneNote(sur evenement: Evenement) async -> ResumeNote? {
        let titre = "\(evenement.nomCourt.prefix(150)) · \(evenement.start.jour.jourEtMois)"
        do {
            // La liste du serveur, pas la copie : une note supprimée hier ne doit pas se rouvrir.
            var connues: [ResumeNote] = []
            let flux: AsyncThrowingStream<Lu<[ResumeNote]>, Error> = session.client.lire("/notes", ["limit": "100", "space": evenement.space])
            for try await lu in flux { connues = lu.valeur }
            if let connue = connues.first(where: { $0.title == titre && $0.space == evenement.space }) {
                ouvrir(connue)
                Task { await ouverte?.modifier() }
                return connue
            }
            let creee: Note = try await session.client.ecrire(.post, "/notes", NouvelleNote(title: titre, space: evenement.space))
            // L'éditeur se prépare pendant que l'écran arrive.
            Task { await ecrire(dans: creee) }
            await Task.yield()
            return ResumeNote(creee)
        } catch {
            session.noter(error)
            avis = Avis(texte: ((error as? ErreurSurvol) ?? .illisible).phrase, sorte: .echec)
            return nil
        }
    }
}
