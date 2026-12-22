import SurvolKit
import SwiftUI

extension ModeleNotes {
    /// « Réseaux · 8 janvier », dans l'espace du cours : la page s'ouvre tout de suite, avec ou sans réseau, et part seule.
    /// Une seule note par cours et par jour : la deuxième fois, on la retrouve, envoyée ou non. Rend ce que l'écran doit
    /// ouvrir ; rien si la note est en train de partir d'un autre écran, et l'avis le dit.
    func prendreUneNote(sur evenement: Evenement) -> Destination? {
        let titre = "\(evenement.nomCourt.prefix(150)) · \(evenement.start.jour.jourEtMois)"
        relireEnAttente()
        if let gardee = enAttente.first(where: { $0.titre == titre && $0.espace == evenement.space }) {
            prendre(gardee)
            if prise == nil { avis = Avis(texte: "Cette note est en train de partir. Réessaie dans un instant.") }
        } else if let connue = noteConnue(titre, evenement.space) {
            return .note(connue)
        } else {
            prendre(titre: titre, dans: evenement.space)
        }
        return prise == nil ? nil : .nouvellePage
    }

    /// Dans ce que l'iPhone sait déjà : la plus récente des listes gardées, et ce qu'on a créé depuis.
    private func noteConnue(_ titre: String, _ espace: String) -> ResumeNote? {
        let listes = [["limit": "100"], ["limit": "100", "space": espace]].compactMap { session.client.enCache("/notes", $0) as Lu<[ResumeNote]>? }
        let recente = listes.max { $0.date < $1.date }
        let creees = Brouillons.creees.filter { $0.le > recente?.date ?? .distantPast }.map(\.note)
        return (creees + (recente?.valeur ?? [])).first { $0.title == titre && $0.space == espace }
    }
}
