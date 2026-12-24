import AuthenticationServices
import Observation
import SurvolKit
import SwiftUI

/// Le compte réglé depuis l'app (ios/ARCHITECTURE.md § 2.5). Chaque action rend ce qu'il faut dire en cas de refus,
/// ou `nil` : l'écran qui l'a lancée le montre. Un 403 est un mot de passe faux, jamais une déconnexion.
@Observable @MainActor
final class ModeleCompte {
    private(set) var compte: CompteSurvol?
    private(set) var titulaire: Titulaire?
    private(set) var appareils: [Appareil]?
    /// L'accord de la messagerie ; `nil` : rien à retirer.
    private(set) var accord: AccordDonne?
    /// Pourquoi il n'y a rien à montrer.
    private(set) var echec: String?
    /// L'iPhone n'a pas de code : les gestes graves se font sur le site.
    private(set) var sansCode = false
    /// Les interrupteurs touchés, tant que le serveur n'a pas répondu.
    var voulus: [String: Bool] = [:]

    @ObservationIgnored private var recu = Date.distantPast
    @ObservationIgnored private var retires: Set<String> = []
    @ObservationIgnored private let session: Session
    @ObservationIgnored private let verrou: VerrouIPhone.Demande

    init(session: Session, verrou: @escaping VerrouIPhone.Demande = VerrouIPhone.demander) {
        self.session = session
        self.verrou = verrou
    }

    // MARK: Lire

    /// La copie de l'iPhone, avant la première image : les lignes ne surgissent pas une à une.
    func amorcer() {
        if titulaire == nil, let lu: Lu<Titulaire> = session.client.enCache("/moi") { titulaire = lu.valeur }
        if compte == nil, let lu: Lu<CompteSurvol> = session.client.enCache("/compte") { recevoir(lu.valeur, lu.date) }
    }

    func amorcerLesAppareils() {
        if appareils == nil, let lu: Lu<[Appareil]> = session.client.enCache("/appareils") { ranger(lu.valeur) }
    }

    /// Une copie plus ancienne ne défait pas un réglage qui vient de changer.
    private func recevoir(_ valeur: CompteSurvol, _ date: Date) {
        guard date > recu else { return }
        recu = date
        compte = valeur
    }

    /// Ce téléphone d'abord, puis l'ordre du serveur ; sans ceux qu'on vient de retirer.
    private func ranger(_ lus: [Appareil]) {
        let restants = lus.filter { !retires.contains($0.id) }
        appareils = restants.filter(\.courant) + restants.filter { !$0.courant }
    }

    func charger() async {
        echec = nil
        await chargerTitulaire()
        do {
            let flux: AsyncThrowingStream<Lu<CompteSurvol>, Error> = session.client.lire("/compte", [:])
            for try await lu in flux { recevoir(lu.valeur, lu.date) }
        } catch is CancellationError {
            return
        } catch {
            let refus = dire(error)
            if compte == nil { echec = refus }
        }
    }

    func chargerTitulaire() async {
        echec = nil
        do {
            let flux: AsyncThrowingStream<Lu<Titulaire>, Error> = session.client.lire("/moi", [:])
            for try await lu in flux { titulaire = lu.valeur }
        } catch is CancellationError {
            return
        } catch {
            let refus = dire(error)
            if titulaire == nil { echec = refus }
        }
    }

    func chargerAppareils() async {
        echec = nil
        do {
            let flux: AsyncThrowingStream<Lu<[Appareil]>, Error> = session.client.lire("/appareils", [:])
            for try await lu in flux { withAnimation(appareils == nil ? nil : .default) { ranger(lu.valeur) } }
        } catch is CancellationError {
            return
        } catch {
            let refus = dire(error)
            if appareils == nil { echec = refus }
        }
    }

    // MARK: Identité, visibilité

    func nommer(prenom: String, nom: String) async -> String? {
        await tenter { try await self.envoyer("PATCH", "/settings", ["first_name": prenom, "last_name": nom]) }
    }

    /// `nil` : supprimer la photo.
    func changerPhoto(_ jpeg: Data?) async -> String? {
        let methode = jpeg == nil ? "DELETE" : "PUT"
        return await tenter { try await self.session.client.regler(methode, "/settings/avatar", corps: jpeg, type: "image/jpeg") }
    }

    func choisirNomUtilisateur(_ nom: String) async -> String? {
        await tenter { self.garder(try await self.envoyer("PUT", "/compte/nom-utilisateur", ["nom": nom])) }
    }

    /// `champ` : `trouvable`, `photo_annuaire` ou `messages_lus`.
    func montrer(_ champ: String, _ oui: Bool) async -> String? {
        voulus[champ] = oui
        defer { voulus[champ] = nil }
        return await tenter { self.garder(try await self.envoyer("PATCH", "/compte/visibilite", [champ: oui])) }
    }

    /// La réponse d'un réglage fait foi ; la copie de l'iPhone se refait derrière, pour la prochaine ouverture.
    private func garder(_ valeur: CompteSurvol?) {
        guard let valeur else { return }
        recevoir(valeur, Date())
        Task { await charger() }
    }

    // MARK: L'accord de la messagerie

    func chargerLAccord() async {
        let flux: AsyncThrowingStream<Lu<ReglagesMessages>, Error> = session.client.lire("/messaging/settings", [:])
        do {
            for try await lu in flux { accord = lu.valeur.agreement }
        } catch {
            session.noter(error)
            // Retiré ailleurs : la copie de l'iPhone le montrait encore.
            if case ErreurSurvol.refus(code: 404, message: _) = error { accord = nil }
        }
    }

    func retirerLAccord() async -> String? {
        await tenter {
            try await self.session.client.regler("DELETE", "/messaging/agreement")
            withAnimation { self.accord = nil }
        }
    }

    // MARK: Gestes graves

    func changerMotDePasse(actuel: String, nouveau: String) async -> String? {
        if let refus = await presence("Changer ton mot de passe Survol.") { return refus }
        do {
            try await session.client.changerMotDePasse(actuel: actuel, nouveau: nouveau)
            return nil
        } catch {
            guard Self.enDoute(error) else { return dire(error) }
            // Un changement réussi a coupé ce téléphone : s'il est encore connecté, rien n'a changé.
            return await encoreConnecte(sinon: "La réponse de Survol s’est perdue : ton mot de passe a sûrement changé. Reconnecte-toi avec le nouveau ; s’il est refusé, avec l’ancien.")
                ? "La réponse de Survol s’est perdue, mais ton mot de passe n’a pas changé. Réessaie."
                : "La réponse de Survol s’est perdue : ton mot de passe a peut-être changé. Si l’app te demande de te reconnecter, essaie le nouveau, puis l’ancien."
        }
    }

    func retirer(_ appareil: Appareil) async -> String? {
        if let refus = await presence("Déconnecter « \(appareil.nom) » de ton compte Survol.") { return refus }
        do {
            try await session.client.regler("DELETE", "/appareils/\(appareil.id)")
        } catch let refus as RefusCompte where refus.code == 404 {
            // Déjà déconnecté : c'est ce qu'on voulait.
        } catch {
            return dire(error)
        }
        retires.insert(appareil.id)
        withAnimation { appareils?.removeAll { $0.id == appareil.id } }
        Task { await chargerAppareils() }
        return nil
    }

    /// Réussie, l'app est déconnectée et le téléphone effacé : l'écran de connexion remplace tout. `reconnecter` ouvre la
    /// page de Survol, pour un compte sans mot de passe seulement.
    func supprimer(motDePasse: String, reconnecter: @MainActor () async throws -> (code: String, verificateur: String)) async -> String? {
        guard let titulaire else { return ErreurSurvol.illisible.phrase }
        if let refus = await presence("Supprimer ton compte Survol.") { return refus }
        do {
            if titulaire.a_mot_de_passe {
                let corps = try JSONEncoder().encode(CorpsSuppression(compte: titulaire.id, motDePasse: motDePasse))
                try await session.client.regler("POST", "/compte/suppression", corps: corps)
            } else {
                let retour = try await reconnecter()
                try await session.client.supprimerLeCompte(titulaire.id, code: retour.code, verificateur: retour.verificateur)
            }
        } catch let erreur as ASWebAuthenticationSessionError where erreur.code == .canceledLogin {
            return "Rien n’a été supprimé : la reconnexion a été fermée."
        } catch {
            guard Self.enDoute(error) else { return dire(error) }
            session.suppressionEnDoute = true
            if await encoreConnecte() {
                session.suppressionEnDoute = false
                return "Survol n’a pas pu supprimer ton compte. Réessaie dans un instant."
            }
            // Un autre écran l'a appris avant nous : `noter` n'a alors rien effacé.
            if session.etat == .deconnectee { await session.seDeconnecter() }
            return "La réponse de Survol s’est perdue : ton compte est peut-être déjà supprimé. Réessaie dès que tu as du réseau."
        }
        await session.seDeconnecter()
        return nil
    }

    // MARK: Ce que tous partagent

    /// `nil` : c'est bien la personne.
    private func presence(_ raison: String) async -> String? {
        let reponse = await verrou(raison)
        sansCode = reponse == .sansCode
        switch reponse {
        case .oui: return nil
        case .non: return "Rien n’a changé : l’iPhone n’a pas pu vérifier que c’est toi."
        case .sansCode: return "Ton iPhone n’a pas de code, donc Survol ne peut pas vérifier que c’est toi. Fais-le sur le site, ou ajoute un code dans les Réglages de l’iPhone."
        }
    }

    /// La demande est peut-être arrivée au serveur, sans que sa réponse nous parvienne.
    static func enDoute(_ erreur: any Error) -> Bool {
        // Un autre écran a appris la fin de la session pendant l'appel.
        if erreur is CancellationError { return true }
        if let refus = erreur as? RefusCompte { return refus.code >= 500 }
        let erreur = erreur as? ErreurSurvol
        return erreur == .horsLigne || erreur == .illisible
    }

    /// Le serveur nous reconnaît-il encore ? S'il dit non, l'app se déconnecte ; sans réseau, on n'en sait rien (faux).
    private func encoreConnecte(sinon message: String? = nil) async -> Bool {
        do {
            try await session.client.regler("GET", "/compte")
            return true
        } catch {
            session.noter(error, message: message)
            return false
        }
    }

    @discardableResult
    private func envoyer(_ methode: String, _ chemin: String, _ corps: some Encodable) async throws -> CompteSurvol? {
        let reponse = try await session.client.regler(methode, chemin, corps: try JSONEncoder().encode(corps))
        // `PATCH /settings` rend autre chose : seul le compte nous sert.
        return chemin.hasPrefix("/compte") ? try JSONDecoder().decode(CompteSurvol.self, from: reponse) : nil
    }

    private func tenter(_ action: @MainActor () async throws -> Void) async -> String? {
        do {
            try await action()
            return nil
        } catch {
            return dire(error)
        }
    }

    private func dire(_ erreur: any Error) -> String {
        session.noter(erreur)
        if let refus = erreur as? RefusCompte { return refus.phrase }
        return ((erreur as? ErreurSurvol) ?? .illisible).phraseDEcran
    }
}
