import Observation
import SurvolKit

/// Les espaces du compte, celui qu'on regarde, et le droit d'écrire. Partagé par tous les écrans.
@Observable @MainActor
final class EspaceActif {
    /// Le slug de la vue d'ensemble (`src/spaces/mod.rs`) : elle réunit tous les espaces non archivés.
    static let ensemble = "perso"

    private(set) var espaces: [Espace] = []
    private(set) var moi: Moi?
    /// raccourci : revient à Perso à chaque lancement ; le retenir demanderait de l'effacer à la déconnexion.
    var slug = EspaceActif.ensemble

    @ObservationIgnored private let session: Session

    init(session: Session) { self.session = session }

    /// Ceux qu'on peut choisir et où l'on peut écrire.
    var ouverts: [Espace] { espaces.filter { !$0.archived } }

    var choisi: Espace? { espace(slug) }

    /// Essai terminé : tout se lit, rien ne s'écrit.
    var lectureSeule: Bool { moi?.lecture_seule ?? false }

    func espace(_ slug: String) -> Espace? { espaces.first { $0.slug == slug } }

    /// Un élément de cet espace se montre-t-il ici ? L'API rend aussi les espaces archivés : on les cache.
    func montre(_ autre: String) -> Bool {
        if slug == Self.ensemble { return espace(autre)?.archived != true }
        return autre == slug
    }

    func charger() async {
        async let espaces: Void = chargerEspaces()
        async let moi: Void = chargerMoi()
        _ = await (espaces, moi)
    }

    private func chargerEspaces() async {
        do {
            let flux: AsyncThrowingStream<Lu<[Espace]>, Error> = session.client.lire("/spaces", [:])
            for try await lu in flux {
                espaces = lu.valeur
                if choisi?.archived != false { slug = Self.ensemble }
            }
        } catch { session.noter(error) }
    }

    private func chargerMoi() async {
        do {
            let flux: AsyncThrowingStream<Lu<Moi>, Error> = session.client.lire("/moi", [:])
            for try await lu in flux { moi = lu.valeur }
        } catch { session.noter(error) }
    }
}
