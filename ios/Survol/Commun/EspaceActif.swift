import Foundation
import Observation
import SurvolKit

/// Les espaces du compte, celui qu'on regarde, et le droit d'écrire. Partagé par tous les écrans.
@Observable @MainActor
final class EspaceActif {
    /// Le slug de la vue d'ensemble (`src/spaces/mod.rs`) : elle réunit tous les espaces non archivés.
    static let ensemble = "perso"

    private(set) var espaces: [Espace] = []
    private(set) var moi: Moi?
    /// Retenu d'un lancement à l'autre, à côté du cache du compte : la déconnexion l'efface avec lui.
    var slug = EspaceActif.ensemble {
        didSet { if slug != oldValue { try? reserve.ecrire(Data(slug.utf8), cle: Self.cleDuSlug, date: Date()) } }
    }

    /// La messagerie est ouverte à ce compte (`ModeleMessages` le demande au serveur) ; éteinte, rien ne la montre.
    var messagerie = false
    /// Change quand l'accord de la messagerie est retiré dans Réglages : `ModeleMessages` relit et ferme tout.
    var retraitsDAccord = 0

    @ObservationIgnored let session: Session
    @ObservationIgnored private let reserve: Cache
    @ObservationIgnored private var espacesRecus = Date.distantPast
    @ObservationIgnored private var moiRecu = Date.distantPast
    private static let cleDuSlug = "app/espace"

    /// Déjà rempli de la copie de l'iPhone : la barre, la couleur et l'espace sont les bons dès la première image.
    init(session: Session) {
        self.session = session
        reserve = Cache(dossier: session.client.dossierDuCache)
        if let lu: Lu<Moi> = session.client.enCache("/moi") { recevoir(lu) }
        guard let lu: Lu<[Espace]> = session.client.enCache("/spaces") else { return }
        espaces = lu.valeur
        espacesRecus = lu.date
        let conversations: Lu<ListeConversations>? = session.client.enCache(ModeleMessages.route)
        messagerie = conversations != nil
        if let (octets, _) = reserve.lire(cle: Self.cleDuSlug), let garde = espace(String(decoding: octets, as: UTF8.self)), !garde.archived {
            slug = garde.slug
        }
    }

    /// Ceux qu'on peut choisir et où l'on peut écrire.
    var ouverts: [Espace] { espaces.filter { !$0.archived } }

    var choisi: Espace? { espace(slug) }

    /// Essai terminé : tout se lit, rien ne s'écrit.
    var lectureSeule: Bool { moi?.lecture_seule ?? false }

    /// Les modules éteints. Tant qu'on ne sait pas, ceux que chaque compte allume lui-même ne se montrent pas.
    /// La messagerie n'est pas dans la liste du serveur : `messagerie` le dit.
    var coupes: [String] { (moi?.modules_coupes ?? EcranModules.facultatifs.map(\.cle)) + (messagerie ? [] : ["messages"]) }

    /// L'interrupteur change l'écran tout de suite ; la réponse du serveur, relue ensuite, a le dernier mot.
    func regler(_ module: String, allume: Bool) {
        moi?.modules_coupes.removeAll { $0 == module }
        if !allume { moi?.modules_coupes.append(module) }
    }

    /// La couleur aussi se voit tout de suite.
    func colorer(_ slug: String, _ couleur: String) {
        guard let i = espaces.firstIndex(where: { $0.slug == slug }) else { return }
        espaces[i].color = couleur
    }

    /// Un réglage refusé : la prochaine lecture remet l'état du serveur, même si elle vient de la copie.
    func oublierLesGestes() {
        espacesRecus = .distantPast
        moiRecu = .distantPast
    }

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
            // La copie passe d'abord : elle ne défait ni une liste plus récente, ni un réglage qui vient de changer.
            for try await lu in flux where lu.date > espacesRecus {
                espacesRecus = lu.date
                espaces = lu.valeur
                if choisi?.archived != false { slug = Self.ensemble }
            }
        } catch { session.noter(error) }
    }

    private func chargerMoi() async {
        do {
            let flux: AsyncThrowingStream<Lu<Moi>, Error> = session.client.lire("/moi", [:])
            for try await lu in flux { recevoir(lu) }
        } catch { session.noter(error) }
    }

    private func recevoir(_ lu: Lu<Moi>) {
        guard lu.date > moiRecu else { return }
        moiRecu = lu.date
        moi = lu.valeur
    }
}
