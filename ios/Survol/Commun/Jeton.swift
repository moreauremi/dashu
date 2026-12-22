import SwiftUI

/// Les couleurs de DESIGN.md § 6.1, définies dans `Assets.xcassets` (clair et
/// sombre) : aucun `if` sur le thème dans le code. L'accent est la seule couleur d'action.
enum Jeton {
    static let fond = Color("fond")
    static let carte = Color("carte")
    static let texte = Color("texte")
    static let texte2 = Color("texte2")
    static let texte3 = Color("texte3")
    static let separateur = Color("separateur")
    static let accentTexte = Color("accentTexte")
    static let danger = Color("danger")
    static let succes = Color("succes")
}
