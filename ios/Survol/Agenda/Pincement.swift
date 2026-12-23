/// Pincer la journée change la hauteur d'une heure ; l'heure sous les doigts reste en place.
struct Pincement: Equatable {
    /// La hauteur d'une heure, en points, à la taille de texte par défaut.
    static let normale = 64.0
    static let bornes = 40.0...96.0

    /// Au début du geste : la hauteur d'une heure, la place des doigts dans la vue, et le défilement.
    let depart: Double
    let doigts: Double
    let defile: Double
    var ampleur: Double = 1

    var densite: Double { min(max(depart * ampleur, Self.bornes.lowerBound), Self.bornes.upperBound) }

    /// Où défiler. `marge` : au-dessus de la première heure, elle ne grandit pas.
    func defilement(marge: Double) -> Double {
        max((defile + doigts - marge) * (densite / depart) + marge - doigts, 0)
    }
}
