import AuthenticationServices
import Observation
import SurvolKit
import SwiftUI

/// Connecté ou non, et le client de l'API que les écrans partagent.
///
/// Un écran qui reçoit une erreur la passe à `noter(_:)` : seul `ErreurSurvol.deconnecte` ramène à
/// l'écran de connexion. Réseau coupé ou serveur indisponible ne déconnectent jamais.
@Observable @MainActor
final class Session {
    enum Etat {
        case connectee, deconnectee
        /// Le trousseau ne se lit pas (iPhone redémarré, jamais déverrouillé) : on ne conclut rien, et on relira.
        case illisible
    }

    private(set) var etat: Etat
    /// La fenêtre de connexion est ouverte, ou le code s'échange.
    private(set) var connexionEnCours = false
    /// À dire sur l'écran de connexion.
    private(set) var message: String?
    /// Change quand l'app revient au premier plan ou quand le réseau revient : les écrans se rechargent
    /// avec `.task(id: session.reveils)`.
    private(set) var reveils = 0

    let client: ClientAPI
    let serveur: URL
    /// Les notes y répondent : reste-t-il un texte que le serveur n'a pas ? (Avant « Se déconnecter ».)
    @ObservationIgnored var resteUnBrouillon: () -> Bool = { false }
    /// La messagerie aussi : un message pas encore parti, ou à moitié écrit.
    @ObservationIgnored var resteUnMessage: () -> Bool = { false }
    /// Les fichiers qui partent. Un écran recréé retrouve cette file : la sienne relirait le journal et enverrait tout deux fois.
    @ObservationIgnored private(set) lazy var envois = EnvoisEnCours(session: self)
    /// La suppression du compte est partie et sa réponse s'est perdue : si le serveur ne nous connaît plus, c'est qu'il
    /// l'a faite, et tout s'efface d'ici, brouillons compris. Gardé même si l'app est tuée.
    @ObservationIgnored var suppressionEnDoute = false { didSet { menage?.douter(suppressionEnDoute) } }

    private let coffre: any Coffre
    private let cache: Cache
    private let brouillons: Brouillons
    private let menage: Menage?
    private let essai: Bool

    init(
        serveur: URL, transport: any Transport, coffre: any Coffre, cache: Cache,
        brouillons: Brouillons = .deLApp, menage: Menage? = nil, essai: Bool = false
    ) {
        self.serveur = serveur
        self.coffre = coffre
        self.cache = cache
        self.brouillons = brouillons
        self.menage = menage
        self.essai = essai
        client = ClientAPI(base: serveur, transport: TransportTemoin(interne: transport), coffre: coffre, cache: cache)
        etat = Self.lire(coffre, menage)
        suppressionEnDoute = menage?.enDoute ?? false
    }

    /// Un trousseau illisible n'est pas une déconnexion : seule une entrée vide l'est.
    /// Tant qu'un ancien jeton n'a pas pu s'effacer, on ne s'en sert pas : on relira.
    private static func lire(_ coffre: any Coffre, _ menage: Menage?) -> Etat {
        guard menage?.faire() != false else { return .illisible }
        do { return try coffre.lire(.renouvellement) == nil ? .deconnectee : .connectee } catch { return .illisible }
    }

    /// Après un trousseau illisible : au déverrouillage, au retour dans l'app, ou à la demande.
    func relire() {
        if etat == .illisible { etat = Self.lire(coffre, menage) }
    }

    // MARK: Se connecter

    /// Ouvre la page de Survol dans la fenêtre du système (jamais une vue web à nous : exigence 1), puis
    /// échange le code. Fermer la fenêtre n'est pas une erreur : on revient sans rien dire.
    func seConnecter(_ fenetre: WebAuthenticationSession) async {
        guard !connexionEnCours else { return }
        if essai {
            message = nil
            try? coffre.ecrire("essai", .renouvellement)
            etat = .connectee
            return
        }
        connexionEnCours = true
        message = nil
        defer { connexionEnCours = false }

        do {
            let (code, verificateur) = try await demanderCode(fenetre)
            try await client.connecter(code: code, verificateur: verificateur)
            // Le nouveau jeton a remplacé l'ancien : il n'y a plus rien à effacer au prochain lancement.
            menage?.connexionReussie()
            etat = .connectee
        } catch let erreur as ASWebAuthenticationSessionError where erreur.code == .canceledLogin {
            return
        } catch is CancellationError {
            return
        } catch is ErreurConnexion {
            message = "La connexion n’a pas pu être vérifiée. Recommence depuis l’app."
        } catch ErreurSurvol.indisponible {
            message = "Survol est momentanément fermé à l’app. Réessaie dans un instant."
        } catch let erreur as ErreurSurvol {
            message = erreur.phrase
        } catch {
            message = "Impossible d’ouvrir la page de connexion. Vérifie ta connexion, puis réessaie."
        }
    }

    /// Un code de connexion, par la page de Survol. `reauth` : une vraie reconnexion, pour prouver qui supprime le compte.
    func demanderCode(_ fenetre: WebAuthenticationSession, reauth: Bool = false) async throws -> (code: String, verificateur: String) {
        // Un secret PKCE et un `etat` neufs à chaque essai.
        guard let demande = DemandeConnexion(base: serveur, canal: Self.canal, reauth: reauth) else { throw ErreurSurvol.illisible }
        let retour = try await fenetre.authenticate(
            using: demande.url,
            callback: .customScheme(DemandeConnexion.schemeRetour),
            preferredBrowserSession: nil,
            additionalHeaderFields: [:]
        )
        return (try demande.code(retour: retour), demande.pkce.verificateur)
    }

    /// Le serveur choisit les moyens de connexion montrés selon le canal.
    private static var canal: Canal {
        #if DEBUG
        .essai
        #else
        .store
        #endif
    }

    // MARK: Se déconnecter

    /// L'écran change tout de suite ; `ClientAPI` efface le téléphone d'abord, puis révoque, même plus tard.
    func seDeconnecter() async {
        message = nil
        etat = .deconnectee
        // Avant d'attendre quoi que ce soit : l'app peut être tuée pendant la révocation.
        brouillons.effacerTout()
        ReponsesEnAttente.deLApp.effacerTout()
        ReponseRetenue.partagee.liberer()
        Partage.effacer()
        suppressionEnDoute = false
        menage?.effacementDemande()
        await client.deconnecter()
        // Le trousseau a refusé, ou un autre compte s'est déjà connecté : la marque reste comme elle est.
        if let vide = try? coffre.lire(.renouvellement) == nil, vide { menage?.effacementFait() }
    }

    /// Une déconnexion faite sans réseau se révoque ici, puis les écrans se rechargent, sauf s'ils viennent de le faire
    /// (`recharger`, faux au lancement).
    func reveiller(recharger: Bool = true) async {
        relire()
        // L'app peut rester ouverte des semaines : les copies trop vieilles partent ici aussi, pas qu'au lancement.
        cache.effacerSiPerime(maintenant: Date())
        await client.reseauRevenu()
        // La suppression restée sans réponse : si le serveur nous connaît encore, elle n'a pas eu lieu.
        if suppressionEnDoute {
            do {
                try await client.regler("GET", "/compte")
                suppressionEnDoute = false
            } catch { noter(error) }
        }
        if recharger { reveils += 1 }
        await client.revoquerEnAttente()
    }

    /// À appeler avec toute erreur reçue d'un appel. `message` : ce que dit alors l'écran de connexion.
    func noter(_ erreur: any Error, message explication: String? = nil) {
        guard let erreur = erreur as? ErreurSurvol, erreur == .deconnecte else { return }
        // Un autre écran l'a appris avant : l'explication, plus précise, remplace sa phrase.
        if etat == .deconnectee, let explication { message = explication }
        guard etat == .connectee else { return }
        message = explication ?? erreur.phrase
        etat = .deconnectee
        if suppressionEnDoute { Task { await seDeconnecter() } }
    }
}

// MARK: L'app au lancement

extension Session {
    /// La session de l'app : le vrai serveur, ou les données d'essai avec `-essai`.
    static func ouvrir() -> Session {
        Partage.effacer()
        let cache = Cache(dossier: Cache.dossier(racine: .applicationSupportDirectory, compte: "courant"))
        #if DEBUG
        if ModeEssai.actif {
            let dossier = URL.temporaryDirectory.appending(path: "essai-\(ProcessInfo.processInfo.processIdentifier)")
            return Session(
                serveur: URL(string: "https://essai.invalid")!,
                transport: TransportEssai(),
                coffre: CoffreMemoire(renouvellement: "essai"),
                cache: Cache(dossier: dossier),
                essai: true
            )
        }
        #endif
        let trousseau = Trousseau()
        cache.effacerSiPerime(maintenant: Date())
        return Session(serveur: adresseDuServeur, transport: TransportReseau(), coffre: trousseau, cache: cache, menage: Menage(coffre: trousseau, dossier: .applicationSupportDirectory))
    }

    /// Fixe, écrite à la construction (`Config/Survol.xcconfig`) : rien dans l'app ne la change (exigence 15).
    private static var adresseDuServeur: URL {
        guard let hote = Bundle.main.object(forInfoDictionaryKey: "SurvolHote") as? String,
              let adresse = URL(string: "https://\(hote)"), adresse.host() == hote
        else { preconditionFailure("SurvolHote absent ou incorrect dans Info.plist") }
        return adresse
    }
}
