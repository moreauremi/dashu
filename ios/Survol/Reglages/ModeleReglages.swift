import Observation
import SurvolKit
import SwiftUI

/// Le thème du compte (`theme` : `system`, `light` ou `dark`). Tant qu'on n'a rien choisi, l'iPhone décide.
enum Apparence: String, CaseIterable, Identifiable, Sendable {
    case system, light, dark

    var id: String { rawValue }

    var titre: String {
        switch self {
        case .system: "Automatique"
        case .light: "Clair"
        case .dark: "Sombre"
        }
    }

    /// `nil` : l'app suit l'iPhone.
    var schema: ColorScheme? {
        switch self {
        case .system: nil
        case .light: .light
        case .dark: .dark
        }
    }
}

/// `PATCH /settings` : seuls les champs donnés changent, et le serveur refuse un champ inconnu.
struct CorpsReglages: Encodable, Sendable {
    var theme: String?
    var mobile_tabs: [String]?
}

/// `POST /compte/suppression` : sans mot de passe pour un compte qui n'en a pas (Microsoft).
struct CorpsSuppression: Encodable, Sendable {
    var mot_de_passe: String?
}

/// Ce que `GET /moi` dira de plus, que `Moi` (SurvolKit) ne porte pas encore.
private struct InfosSuppression: Codable, Sendable {
    var a_mot_de_passe: Bool?
}

/// Les réglages du compte, partagés par Plus, la barre du bas et les écrans de Réglages. Un réglage change
/// l'écran tout de suite, puis part au serveur ; un refus remet l'état du serveur et le dit. Tout se modifie
/// en ligne : hors connexion ou en lecture seule, les réglages se lisent seulement.
@Observable @MainActor
final class ModeleReglages {
    private(set) var reglages: Reglages?
    /// Le premier chargement a échoué et il n'y a rien en cache.
    private(set) var echec: ErreurSurvol?
    private(set) var horsLigne = false
    var avis: Avis?
    /// La photo du compte ; `nil` : l'initiale.
    private(set) var photo: UIImage?
    @ObservationIgnored private var photoLue = Date.distantPast

    @ObservationIgnored private let session: Session
    @ObservationIgnored private let espaces: EspaceActif
    @ObservationIgnored private var recue = Date.distantPast
    /// Les écritures partent une par une, dans l'ordre des gestes.
    @ObservationIgnored private var file: Task<Void, Never>?
    @ObservationIgnored private var ecritures = 0

    init(session: Session, espaces: EspaceActif) {
        self.session = session
        self.espaces = espaces
    }

    /// Se lit et s'écrit comme un réglage : choisir un thème l'envoie au serveur.
    var apparence: Apparence {
        get { Apparence(rawValue: reglages?.theme ?? "") ?? .system }
        set {
            guard peutEcrire, newValue != apparence else { return }
            changer(CorpsReglages(theme: newValue.rawValue)) { $0.theme = newValue.rawValue }
        }
    }

    /// Les clés de la barre du bas : celles du compte, sans les modules coupés.
    var clesDeLaBarre: [String] {
        RaccourcisBarre.visibles(reglages?.mobile_tabs ?? Barre.parDefaut, coupes: espaces.moi?.modules_coupes ?? [])
    }

    var peutEcrire: Bool { !horsLigne && !espaces.lectureSeule }

    // MARK: Lire

    func charger() async {
        do {
            let flux: AsyncThrowingStream<Lu<Reglages>, Error> = session.client.lire("/settings", [:])
            for try await lu in flux {
                horsLigne = lu.horsLigne
                // Le cache passe d'abord : il n'écrase ni une copie plus récente, ni un geste en cours.
                guard ecritures == 0, lu.date > recue else { continue }
                recue = lu.date
                reglages = lu.valeur
                echec = nil
            }
        } catch is CancellationError {
            return
        } catch {
            session.noter(error)
            let erreur = (error as? ErreurSurvol) ?? .illisible
            if reglages == nil {
                echec = erreur
            } else if erreur != .deconnecte {
                avis = Avis(texte: erreur.phrase, sorte: .echec)
            }
        }
    }

    /// La copie du téléphone d'abord, puis celle du serveur, au plus toutes les cinq minutes : rien ne dit qu'elle a changé.
    func chargerLaPhoto() async {
        guard let reglages else { return }
        let chemin = "/settings/avatar"
        guard reglages.has_avatar else {
            photo = nil
            photoLue = .distantPast
            return
        }
        if photo == nil { photo = session.client.octetsGardes(chemin).flatMap(UIImage.init) }
        guard photoLue.timeIntervalSinceNow < -300 else { return }
        do {
            photo = try await session.client.lireOctets(chemin).flatMap(UIImage.init)
            photoLue = Date()
        } catch { session.noter(error) }
    }

    // MARK: Écrire

    func changer(_ corps: CorpsReglages, _ localement: (inout Reglages) -> Void) {
        guard var apres = reglages else { return }
        localement(&apres)
        reglages = apres
        envoyer(espacesAussi: false) { client in
            let _: Vide = try await client.ecrire(.patch, "/settings", corps)
        }
    }

    /// `PATCH /spaces/{slug}` : la couleur d'un espace qui est à soi.
    func colorer(_ slug: String, _ couleur: String) {
        envoyer(espacesAussi: true) { client in
            let _: Vide = try await client.ecrire(.patch, "/spaces/\(slug)", ["color": couleur])
        }
    }

    private func envoyer(espacesAussi: Bool, _ appel: @escaping @Sendable (ClientAPI) async throws -> Void) {
        let client = session.client
        ecritures += 1
        let avant = file
        file = Task { [weak self] in
            await avant?.value
            do {
                try await appel(client)
                await self?.termine(erreur: nil, espacesAussi: espacesAussi)
            } catch {
                await self?.termine(erreur: error, espacesAussi: espacesAussi)
            }
        }
    }

    /// Après la dernière écriture, on relit : l'écran montre ce que le serveur a vraiment gardé, et le cache aussi.
    private func termine(erreur: (any Error)?, espacesAussi: Bool) async {
        ecritures -= 1
        if let erreur {
            session.noter(erreur)
            let lisible = (erreur as? ErreurSurvol) ?? .illisible
            if lisible != .deconnecte { avis = Avis(texte: lisible.phrase, sorte: .echec) }
            recue = .distantPast
        }
        guard ecritures == 0 else { return }
        await charger()
        if espacesAussi { await espaces.charger() }
    }

    // MARK: Supprimer le compte

    /// `a_mot_de_passe` de `GET /moi` : `nil` tant que le serveur ne le dit pas.
    func exigeUnMotDePasse() async -> Bool? {
        var reponse: Bool?
        let flux: AsyncThrowingStream<Lu<InfosSuppression>, Error> = session.client.lire("/moi", [:])
        // Une erreur n'est pas un refus : sans réponse, l'écran laisse le champ facultatif.
        do { for try await lu in flux { reponse = lu.valeur.a_mot_de_passe } } catch {}
        return reponse
    }

    /// Rend ce qu'il faut dire si le serveur refuse. Sinon l'app est déconnectée et le téléphone effacé :
    /// l'écran de connexion remplace tout, y compris l'écran qui attendait cette réponse.
    func supprimerLeCompte(motDePasse: String) async -> ErreurSurvol? {
        do {
            let corps = CorpsSuppression(mot_de_passe: motDePasse.isEmpty ? nil : motDePasse)
            let _: Vide = try await session.client.ecrire(.post, "/compte/suppression", corps)
            await session.seDeconnecter()
            return nil
        } catch {
            session.noter(error)
            return (error as? ErreurSurvol) ?? .illisible
        }
    }
}

// MARK: La barre du bas, côté réglages

/// Les clés de `mobile_tabs` (`src/tabbar.rs`) et ce que l'app en fait.
enum RaccourcisBarre {
    /// Les raccourcis qui sont des écrans de l'app. Les autres clés (`new-note`, `search`, `settings`) sont des
    /// actions du site : l'app ne les met pas dans sa barre, mais ne les efface pas de ceux qui les ont choisies.
    static let ecrans = ["dashboard", "tasks", "notes", "files", "calendar"]

    /// Ce que montre la barre : les écrans du compte, sans module coupé. Sans aucun écran, les onglets par défaut.
    static func visibles(_ reglees: [String], coupes: [String]) -> [String] {
        let liste = reglees.filter { Onglet(cle: $0) != nil && !coupes.contains($0) }
        return liste.isEmpty ? Barre.parDefaut.filter { !coupes.contains($0) } : liste
    }

    /// Ce qu'on envoie : les écrans choisis, dans l'ordre, puis les actions du site déjà là, tant que la barre
    /// (4 au plus pour le serveur) a de la place.
    static func aEnregistrer(choisis: [String], anciennes: [String]) -> [String] {
        let actions = anciennes.filter { !ecrans.contains($0) }
        return Array((choisis + actions).prefix(Barre.maximum))
    }

    /// Les écrans qui n'ont pas leur onglet, et que Plus ouvre : ni dans la barre, ni coupés.
    static func horsBarre(_ onglets: [Onglet], coupes: [String]) -> [Onglet] {
        Onglet.allCases.filter { onglet in
            guard let cle = onglet.cle else { return false }
            return !onglets.contains(onglet) && !coupes.contains(cle)
        }
    }

    /// `cle` d'un cran vers le haut (`pas` négatif) ou vers le bas ; la liste telle quelle au bord.
    static func decaler(_ liste: [String], _ cle: String, pas: Int) -> [String] {
        guard let i = liste.firstIndex(of: cle), liste.indices.contains(i + pas) else { return liste }
        var decalee = liste
        decalee.swapAt(i, i + pas)
        return decalee
    }
}

extension Onglet {
    /// La clé de `mobile_tabs` (l'inverse de `init(cle:)`) ; `nil` pour « Plus », qui n'en a pas.
    var cle: String? {
        switch self {
        case .accueil: "dashboard"
        case .taches: "tasks"
        case .notes: "notes"
        case .fichiers: "files"
        case .agenda: "calendar"
        case .plus: nil
        }
    }
}
