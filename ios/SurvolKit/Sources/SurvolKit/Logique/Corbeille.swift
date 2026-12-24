// La corbeille (`GET /trash`, src/trash/mod.rs) : ce que l'app en montre, et quand le serveur efface pour de bon.

import Foundation

extension ElementCorbeille {
    /// Le numéro seul ne suffit pas : une note et un fichier peuvent avoir le même.
    public var cle: String { "\(kind)-\(id)" }

    /// L'app ne restaure pas un espace (403) : il se retrouve sur le site.
    public var restaurable: Bool { ["note", "fichier", "dossier", "tableau"].contains(kind) }

    /// Le jour où il s'efface, `jours` après la suppression (réglage `trash_days`). C'est le réglage du propriétaire de
    /// l'espace qui compte : `nil` si l'espace n'est pas à moi, ou n'est plus connu.
    public func disparition(jours: Int, espaces: [Espace]) -> Jour? {
        // raccourci : l'API ne donne que le nom de l'espace ; deux espaces du même nom doivent être à moi tous les deux.
        let origine = espaces.filter { $0.name == origin }
        guard !origine.isEmpty, origine.allSatisfy(\.mine) else { return nil }
        return deleted_at.jour.ajouter(jours: jours)
    }
}
