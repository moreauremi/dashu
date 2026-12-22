import SurvolKit

extension ErreurSurvol {
    /// Ce qu'on dit à la personne : une phrase, jamais un code.
    var phrase: String {
        switch self {
        case .deconnecte: "Reconnecte-toi pour continuer. Ce que tu as écrit est gardé."
        case .horsLigne: "Impossible de joindre Survol. Vérifie ta connexion."
        case .indisponible: "Survol est momentanément indisponible. Ce n’est pas de ta faute, réessaie dans un instant."
        case .lectureSeule(let message): message
        case .conflit: "Cet élément a changé entre-temps. Regarde-le, puis recommence."
        case .refus(code: 404, message: _): "Cet élément n’existe plus, ou tu n’y as plus accès."
        case .refus(code: 403, message: _): "Tu n’as plus accès à cet élément."
        case .refus(_, let message): message
        case .illisible: "Survol a répondu quelque chose que l’app ne comprend pas. Mets l’app à jour, puis réessaie."
        }
    }
}
