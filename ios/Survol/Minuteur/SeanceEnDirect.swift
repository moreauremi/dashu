import ActivityKit
import SurvolKit

/// La séance sur l'écran verrouillé : lancée par l'app (`Systeme`), dessinée par le widget. Fichier compilé dans les deux cibles.
struct SeanceEnDirect: ActivityAttributes {
    typealias ContentState = SeanceAffichee
}
