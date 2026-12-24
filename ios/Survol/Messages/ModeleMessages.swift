import Foundation
import Observation
import SurvolKit
import SwiftUI

/// La messagerie de l'app : la liste, la pastille, les envois et le canal en direct. Un seul exemplaire, tenu par la barre :
/// la pastille vit même quand l'écran n'est pas ouvert.
@Observable @MainActor
final class ModeleMessages {
    static let route = "/messaging/conversations"

    private(set) var liste: [ResumeConversation] = []
    private(set) var nonLus = 0
    /// Les demandes par `@nom` ; `nil` : ce compte n'en a pas.
    private(set) var demandes: DemandesMessages?
    /// Ce qu'il faut accepter avant d'utiliser la messagerie ; `nil` : elle est ouverte.
    private(set) var accord: AccordMessagerie?
    /// Rien n'est encore arrivé.
    private(set) var charge = true
    private(set) var erreur: ErreurSurvol?
    private(set) var horsLigne = false
    /// « Dire quand j'ai lu » ; `nil` tant que le serveur ne l'a pas dit.
    private(set) var luMontre: Bool?
    /// Les motifs d'un signalement ; vide : signaler et bloquer sont éteints sur le serveur, rien ne les montre.
    private(set) var motifs: [MotifSignalement] = []
    var avis: Avis?
    /// Mes messages pas encore confirmés. À part de `file`, qui change à chaque frappe : le fil n'a pas à se redessiner.
    private(set) var envois: [EnvoiMessage] = []
    /// Ce qui n'est pas encore parti, et les brouillons, dans un fichier.
    @ObservationIgnored private(set) var file = FileMessages() {
        didSet {
            guard file != oldValue else { return }
            let envoisChanges = file.envois != oldValue.envois
            if envoisChanges { envois = file.envois }
            garder(toutDeSuite: envoisChanges)
        }
    }

    @ObservationIgnored let session: Session
    @ObservationIgnored let espaces: EspaceActif
    @ObservationIgnored weak var ouverte: ModeleConversation?
    /// Les fils déjà vus : une conversation rouverte s'affiche dans la même image.
    @ObservationIgnored var fils: [Int: (fil: FilMessages, date: Date)] = [:]

    @ObservationIgnored private var compte: Int?
    @ObservationIgnored private var canal: CanalDirect?
    @ObservationIgnored private var recue = Date.distantPast
    /// Une réponse à une demande plus ancienne ne remplace pas la plus récente.
    @ObservationIgnored private var demande = 0
    @ObservationIgnored private var appliquee = 0
    @ObservationIgnored private var relectureDemandee = false
    @ObservationIgnored private var envoiEnCours = false
    @ObservationIgnored private var coupures = 0
    @ObservationIgnored private var essaisDuCanal = 0
    @ObservationIgnored private var nouvelEssai: Task<Void, Never>?
    @ObservationIgnored private var ecriture: Task<Void, Never>?

    init(session: Session, espaces: EspaceActif) {
        self.session = session
        self.espaces = espaces
    }

    // MARK: Le canal en direct

    /// Tant que l'app est à l'écran : relit tout, puis écoute, et recommence après chaque coupure. L'annuler ferme le canal.
    func vivre(_ moi: Int) async {
        reprendreLaFile(moi)
        if charge, let lu: Lu<ListeConversations> = session.client.enCache(Self.route) {
            (liste, nonLus, accord) = (lu.valeur.conversations, lu.valeur.unread, lu.valeur.agreement)
            (demandes, recue, charge) = (lu.valeur.requests, lu.date, false)
        }
        await charger()
        await ouverte?.charger()
        guard !ModeEssai.actif else { return }
        essaisDuCanal = 0
        var refuse = false
        while !Task.isCancelled, espaces.messagerie, accord == nil, session.etat == .connectee {
            do {
                let requete = try await session.client.requeteAuthentifiee("/messaging/live", apresRefus: refuse)
                refuse = false
                guard let canal = CanalDirect(requete) else { return }
                self.canal = canal
                do {
                    try await canal.ecouter { [weak self] in self?.recevoir($0) }
                } catch {
                    refuse = canal.code == 401
                }
                self.canal = nil
                // Messagerie éteinte entre-temps : la liste le dira, et l'onglet s'en ira.
                if canal.code == 404 { await charger() }
            } catch {
                session.noter(error)
            }
            guard !Task.isCancelled else { return }
            let attente = FileMessages.attente(essai: essaisDuCanal, base: 1, hasard: .random(in: 0...1))
            essaisDuCanal += 1
            try? await Task.sleep(for: .seconds(attente))
        }
    }

    private func recevoir(_ evenement: EvenementDirect) {
        switch evenement {
        case .pret:
            // Ce qui s'est passé pendant la coupure n'est pas redit : tout se relit.
            essaisDuCanal = 0
            relancer()
            relireLaListe()
            Task { await ouverte?.charger() }
        case .message(let message):
            confirmer([message])
            ouverte?.recevoir(message)
            relireLaListe()
        case .conversation(let id):
            if ouverte?.id == id { Task { await ouverte?.charger() } }
            relireLaListe()
        case .lu(let id, let lecteur, let jusqua):
            if ouverte?.id == id { ouverte?.lu(par: lecteur, jusqua: jusqua) }
            if lecteur == compte { relireLaListe() }
        case .ecrit(let id, let auteur, let nom):
            if ouverte?.id == id { ouverte?.ecrit(auteur, nom) }
        case .demande:
            relireLaListe()
        case .fini:
            break
        }
    }

    func direQueJecris(dans conversation: Int) {
        guard let canal else { return }
        Task { await canal.ecrit(dans: conversation) }
    }

    // MARK: La liste

    var invitations: [ResumeConversation] { liste.filter(\.invitation) }
    var conversations: [ResumeConversation] { liste.filter { !$0.invitation } }

    func charger() async {
        demande += 1
        let mienne = demande
        do {
            let flux: AsyncThrowingStream<Lu<ListeConversations>, Error> = session.client.lire(Self.route, [:])
            for try await lu in flux {
                horsLigne = lu.horsLigne
                guard mienne >= appliquee, lu.date > recue else { continue }
                appliquee = mienne
                recue = lu.date
                if lu.valeur.agreement != nil { fermerSansAccord() }
                withAnimation(charge ? nil : .snappy) {
                    liste = lu.valeur.conversations
                    nonLus = lu.valeur.unread
                    accord = lu.valeur.agreement
                    demandes = lu.valeur.requests
                    charge = false
                }
                espaces.messagerie = true
            }
            erreur = nil
        } catch is CancellationError {
            return
        } catch {
            session.noter(error)
            if case ErreurSurvol.refus(code: 404, message: _) = error {
                eteindre()
            } else if charge {
                erreur = (error as? ErreurSurvol) ?? .illisible
            }
        }
    }

    /// Le serveur n'a pas (ou plus) de messagerie pour ce compte : l'onglet s'en va, et la copie de l'iPhone aussi.
    private func eteindre() {
        espaces.messagerie = false
        liste = []
        nonLus = 0
        accord = nil
        demandes = nil
        recue = .distantPast
        oublierLaCopie(Self.route)
    }

    // MARK: L'accord

    /// Rend ce qu'il faut dire en cas d'échec. Accepter deux fois ne change rien : après une réponse perdue, on recommence.
    /// `demandes` : la réponse à la question, si elle en a une.
    func accepter(_ texte: AccordMessagerie, demandes: Bool? = nil) async -> String? {
        do {
            let _: Vide = try await session.client.ecrire(.put, "/messaging/agreement", CorpsAccord(version: texte.version, requests: demandes))
        } catch ErreurSurvol.conflit {
            await charger()
            return "Ce texte vient de changer. Relis-le avant d’accepter."
        } catch {
            session.noter(error)
            return ((error as? ErreurSurvol) ?? .illisible).phrase
        }
        // La copie vide d'avant l'accord ne revient pas : sans réseau, l'écran le dit et propose de réessayer.
        oublierLaCopie(Self.route)
        withAnimation(.snappy) { (accord, charge) = (nil, true) }
        await charger()
        await chargerReglages()
        return nil
    }

    /// L'écran reste, sans le bouton de refus : accepter plus tard se fait au même endroit.
    func refuser() async -> String? {
        do {
            try await session.client.supprimer("/messaging/agreement")
        } catch {
            session.noter(error)
            return ((error as? ErreurSurvol) ?? .illisible).phrase
        }
        await charger()
        return nil
    }

    /// Pas encore d'accord, ou retiré, ici ou sur le site : rien ne reste lisible, et rien ne partira tout seul plus tard.
    private func fermerSansAccord() {
        for conversation in liste { oublierLaCopie("\(Self.route)/\(conversation.id)") }
        fils = [:]
        luMontre = nil
        for envoi in file.envois where envoi.refus == nil { file.refuser(envoi.key, "Pas envoyé : la messagerie attend ton accord.") }
    }

    func oublierLaCopie(_ chemin: String) {
        Cache(dossier: session.client.dossierDuCache).supprimer(cle: chemin)
    }

    /// Plusieurs événements à la suite ne font qu'une lecture.
    func relireLaListe() {
        guard !relectureDemandee else { return }
        relectureDemandee = true
        Task {
            try? await Task.sleep(for: .milliseconds(250))
            relectureDemandee = false
            await charger()
        }
    }

    /// Lue ici : la pastille n'attend pas le serveur.
    func marquerLue(_ id: Int) {
        guard let i = liste.firstIndex(where: { $0.id == id }), liste[i].unread > 0 else { return }
        withAnimation(.snappy) {
            if !liste[i].muted { nonLus = max(0, nonLus - liste[i].unread) }
            liste[i].unread = 0
        }
    }

    func repondre(_ id: Int, accepter: Bool) async {
        withAnimation(.snappy) {
            if !accepter { liste.removeAll { $0.id == id } } else if let i = liste.firstIndex(where: { $0.id == id }) { liste[i].state = "actif" }
            nonLus = max(0, nonLus - 1)
        }
        await tenter { let _: Vide = try await $0.ecrire(.post, "\(Self.route)/\(id)/answer", ["accept": accepter]) }
        await charger()
    }

    // MARK: Les demandes par @nom

    /// La conversation, si on pouvait déjà lui écrire. `nil` : la demande est partie, et rien ne dit si elle est arrivée.
    func demander(_ nom: String) async throws -> Int? {
        let suite: SuiteDemande = try await session.client.ecrire(.post, "/messaging/requests", ["username": nom])
        relireLaListe()
        return suite.conversation
    }

    /// Rend la conversation ouverte en acceptant.
    func repondre(a demande: DemandeRecue, accepter: Bool) async -> Int? {
        let suite: SuiteDemande? = await tenter { try await $0.ecrire(.post, "/messaging/requests/\(demande.id)/answer", ["accept": accepter]) }
        if suite != nil {
            withAnimation(.snappy) {
                demandes?.received.removeAll { $0.id == demande.id }
                nonLus = max(0, nonLus - 1)
            }
        }
        // Une demande retirée ou expirée (404) s'en va aussi.
        await charger()
        return suite?.conversation
    }

    func recevoirDesDemandes(_ oui: Bool) async {
        let avant = demandes
        withAnimation(.snappy) {
            demandes?.enabled = oui
            demandes?.question = nil
        }
        let fait: Vide? = await tenter { try await $0.ecrire(.put, "/messaging/settings", ["requests": oui]) }
        if fait == nil { withAnimation(.snappy) { demandes = avant } }
        await charger()
    }

    // MARK: Nouvelle conversation

    /// À qui l'on peut écrire : l'école pour ses comptes, les espaces partagés pour un compte personnel.
    var portee: String { espaces.moi?.ecole == nil ? "avec qui tu partages un espace" : "de ton école" }

    func personnes(_ mots: String) async throws -> [Personne] {
        var gens: [Personne] = []
        let flux: AsyncThrowingStream<Lu<[Personne]>, Error> = session.client.lire("/messaging/people", ["q": mots])
        for try await lu in flux { gens = lu.valeur }
        return gens
    }

    /// À une personne, la conversation avec elle ; à plusieurs, un groupe où chacun est invité.
    func commencer(avec comptes: [Int], titre: String) async throws -> Int {
        let creee: ConversationCreee
        if comptes.count == 1 {
            creee = try await session.client.ecrire(.post, Self.route, ["user": comptes[0]])
        } else {
            creee = try await session.client.ecrire(.post, "/messaging/groups", NouveauGroupe(title: titre, users: comptes))
        }
        relireLaListe()
        return creee.id
    }

    // MARK: « Lu »

    func chargerReglages() async {
        let flux: AsyncThrowingStream<Lu<ReglagesMessages>, Error> = session.client.lire("/messaging/settings", [:])
        do { for try await lu in flux { luMontre = lu.valeur.read_receipts } } catch { session.noter(error) }
    }

    func chargerLesMotifs() async {
        let route = "/reports/reasons"
        let flux: AsyncThrowingStream<Lu<[MotifSignalement]>, Error> = session.client.lire(route, [:])
        do {
            for try await lu in flux { motifs = lu.valeur }
        } catch {
            session.noter(error)
            if case ErreurSurvol.refus(code: 404, message: _) = error {
                motifs = []
                oublierLaCopie(route)
            }
        }
    }

    func montrerLu(_ oui: Bool) async {
        let avant = luMontre
        luMontre = oui
        let fait: Vide? = await tenter { try await $0.ecrire(.put, "/messaging/settings", ReglagesMessages(read_receipts: oui)) }
        if fait == nil { luMontre = avant }
    }

    // MARK: Envoyer

    func envoyer(_ texte: String, a conversation: Int, reponse: CitationMessage?) {
        file.ajouter(texte, a: conversation, reponse: reponse)
        relancer()
    }

    func renvoyer(_ envoi: EnvoiMessage) {
        file.renvoyer(envoi.key)
        relancer()
    }

    func renoncer(_ envoi: EnvoiMessage) { file.retirer(envoi.key) }

    func noter(brouillon: String, _ conversation: Int) { file.noter(brouillon: brouillon, conversation) }

    /// Le serveur a ces messages-là : ceux que j'ai envoyés n'attendent plus, même si sa réponse s'était perdue.
    func confirmer(_ messages: [Message]) {
        for message in messages where message.author?.id == compte {
            if let cle = message.key, file.contient(cle) { file.retirer(cle) }
        }
    }

    private func relancer() {
        file.relancer()
        vider()
    }

    /// Un à la fois : l'ordre d'écriture est gardé.
    private func vider() {
        guard !envoiEnCours, accord == nil, session.etat == .connectee else { return }
        envoiEnCours = true
        Task {
            while let envoi = file.suivant() {
                do {
                    let recu: Message = try await session.client.ecrire(
                        .post, "\(Self.route)/\(envoi.conversation)/messages", NouveauMessage(envoi)
                    )
                    coupures = 0
                    // D'abord dans le fil, puis hors de la file : jamais un instant sans le message.
                    ouverte?.recevoir(recu)
                    file.retirer(envoi.key)
                    relireLaListe()
                } catch {
                    session.noter(error)
                    echouer(envoi, error)
                }
            }
            envoiEnCours = false
        }
    }

    private func echouer(_ envoi: EnvoiMessage, _ erreur: any Error) {
        guard let erreur = erreur as? ErreurSurvol, erreur != .deconnecte else { return file.couper() }
        guard erreur.serveurInjoignable else { return file.refuser(envoi.key, erreur.phrase) }
        file.couper()
        nouvelEssai?.cancel()
        let attente = FileMessages.attente(essai: coupures, base: 3, hasard: 1)
        coupures += 1
        nouvelEssai = Task {
            try? await Task.sleep(for: .seconds(attente))
            if !Task.isCancelled { relancer() }
        }
    }

    // MARK: Le fichier

    /// À côté des brouillons des notes : il survit à une session expirée, et part avec « Se déconnecter » (`Brouillons.effacerTout`).
    /// L'écriture est celle du cache : atomique, protégée, hors sauvegarde.
    private static let reserve = Cache(dossier: Brouillons.deLApp.dossier)
    private static func cle(_ compte: Int) -> String { "messages-\(compte)" }

    private func reprendreLaFile(_ moi: Int) {
        guard compte != moi else { return relancer() }
        if let (octets, _) = Self.reserve.lire(cle: Self.cle(moi)), var gardee = try? JSONDecoder().decode(FileMessages.self, from: octets) {
            // L'app a pu être tuée pendant un envoi : il repart, avec la même clé.
            gardee.couper()
            file = gardee
        }
        compte = moi
        session.resteUnMessage = { [weak self] in self?.file.vide == false }
        relancer()
    }

    /// Un envoi s'écrit aussitôt ; un brouillon, quand la frappe s'arrête, ou quand on quitte l'écran.
    private func garder(toutDeSuite: Bool) {
        ecriture?.cancel()
        guard !toutDeSuite else { return ecrireLeFichier() }
        ecriture = Task {
            try? await Task.sleep(for: .milliseconds(400))
            if !Task.isCancelled { ecrireLeFichier() }
        }
    }

    func ecrireLeFichier() {
        ecriture?.cancel()
        // Une réponse en vol ne recrée pas un fichier que la déconnexion vient d'effacer.
        guard let compte, session.etat == .connectee else { return }
        guard !file.vide else { return Self.reserve.supprimer(cle: Self.cle(compte)) }
        guard let octets = try? JSONEncoder().encode(file) else { return }
        try? Self.reserve.ecrire(octets, cle: Self.cle(compte), date: Date())
    }

    // MARK: Aides

    /// Un geste dont l'échec se dit ; `nil` s'il a échoué.
    @discardableResult
    func tenter<T>(_ appel: @MainActor (ClientAPI) async throws -> T) async -> T? {
        do {
            return try await appel(session.client)
        } catch is CancellationError {
            return nil
        } catch {
            session.noter(error)
            let erreur = (error as? ErreurSurvol) ?? .illisible
            if erreur != .deconnecte { avis = Avis(texte: erreur.phrase, sorte: .echec) }
            return nil
        }
    }
}
