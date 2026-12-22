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

    private let coffre: any Coffre
    private let essai: Bool

    init(serveur: URL, transport: any Transport, coffre: any Coffre, cache: Cache, essai: Bool = false) {
        self.serveur = serveur
        self.coffre = coffre
        self.essai = essai
        client = ClientAPI(base: serveur, transport: TransportTemoin(interne: transport), coffre: coffre, cache: cache)
        etat = Self.lire(coffre)
    }

    /// Un trousseau illisible n'est pas une déconnexion : seule une entrée vide l'est.
    private static func lire(_ coffre: any Coffre) -> Etat {
        do { return try coffre.lire(.renouvellement) == nil ? .deconnectee : .connectee } catch { return .illisible }
    }

    /// Après un trousseau illisible : au déverrouillage, au retour dans l'app, ou à la demande.
    func relire() {
        if etat == .illisible { etat = Self.lire(coffre) }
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
            // Un secret PKCE et un `etat` neufs à chaque essai.
            guard let demande = DemandeConnexion(base: serveur, canal: Self.canal) else { throw ErreurSurvol.illisible }
            let retour = try await fenetre.authenticate(
                using: demande.url,
                callback: .customScheme(DemandeConnexion.schemeRetour),
                preferredBrowserSession: nil,
                additionalHeaderFields: [:]
            )
            try await client.connecter(code: demande.code(retour: retour), verificateur: demande.pkce.verificateur)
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
        await client.deconnecter()
    }

    /// Une déconnexion faite sans réseau se révoque ici, puis les écrans se rechargent.
    func reveiller() async {
        relire()
        reveils += 1
        await client.revoquerEnAttente()
    }

    /// À appeler avec toute erreur reçue d'un appel.
    func noter(_ erreur: any Error) {
        guard let erreur = erreur as? ErreurSurvol, erreur == .deconnecte, etat == .connectee else { return }
        message = erreur.phrase
        etat = .deconnectee
    }
}

// MARK: L'app au lancement

extension Session {
    /// La session de l'app : le vrai serveur, ou les données d'essai avec `-essai`.
    static func ouvrir() -> Session {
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
        // `UserDefaults` disparaît avec l'app, pas le trousseau. Téléphone encore verrouillé : on ne conclut rien.
        if UIApplication.shared.isProtectedDataAvailable, !UserDefaults.standard.bool(forKey: "installee") {
            trousseau.vider()
            UserDefaults.standard.set(true, forKey: "installee")
        }
        cache.effacerSiPerime(maintenant: Date())
        return Session(serveur: adresseDuServeur, transport: TransportReseau(), coffre: trousseau, cache: cache)
    }

    /// Fixe, écrite à la construction (`Config/Survol.xcconfig`) : rien dans l'app ne la change (exigence 15).
    private static var adresseDuServeur: URL {
        guard let hote = Bundle.main.object(forInfoDictionaryKey: "SurvolHote") as? String,
              let adresse = URL(string: "https://\(hote)"), adresse.host() == hote
        else { preconditionFailure("SurvolHote absent ou incorrect dans Info.plist") }
        return adresse
    }
}
