import Foundation
import Observation
import SurvolKit
import SwiftUI

/// Une conversation ouverte : son fil, ce que la saisie prépare, et qui écrit.
@Observable @MainActor
final class ModeleConversation {
    let id: Int
    private(set) var fil: FilMessages?
    private(set) var erreur: ErreurSurvol?
    private(set) var horsLigne = false
    /// Quittée, retirée ou refusée : l'écran se ferme.
    private(set) var partie = false
    private(set) var anciensEnCours = false
    /// Qui écrit en ce moment, par compte.
    private(set) var ecrivent: [Int: String] = [:]

    var texte = "" { didSet { if texte != oldValue { saisir() } } }
    private(set) var reponse: CitationMessage?
    private(set) var modifie: Message?
    /// Change à chaque réaction que je pose : le retour haptique.
    private(set) var reactionsPosees = 0

    /// Le bas du fil est à l'écran, et l'app est devant : ce qui arrive est lu.
    @ObservationIgnored var enBas = true
    @ObservationIgnored var visible = false

    @ObservationIgnored let messages: ModeleMessages
    @ObservationIgnored private var recue = Date.distantPast
    @ObservationIgnored private var demande = 0
    @ObservationIgnored private var appliquee = 0
    @ObservationIgnored private var lectures = 0
    /// Reçus par le canal pendant une lecture : sa réponse a pu partir avant eux.
    @ObservationIgnored private var entreTemps: [Message] = []
    @ObservationIgnored private var luEnvoye = 0
    @ObservationIgnored private var dernierEcrit = Date.distantPast
    @ObservationIgnored private var minuteurs: [Int: Task<Void, Never>] = [:]

    init(id: Int, messages: ModeleMessages) {
        self.id = id
        self.messages = messages
        if let garde = messages.fils[id] { (fil, recue) = (garde.fil, garde.date) }
    }

    private var route: String { "\(ModeleMessages.route)/\(id)" }
    private var client: ClientAPI { messages.session.client }
    var moi: Int { messages.espaces.moi?.id ?? 0 }
    var attente: [EnvoiMessage] { messages.envois.filter { $0.conversation == id } }

    /// L'écran s'en va : le fil reste sous la main, le brouillon est écrit.
    func ranger() {
        if let fil { messages.fils[id] = (fil, recue) }
        messages.ecrireLeFichier()
    }

    // MARK: Lire

    /// Le fil gardé sur l'iPhone, dès la première image de l'écran.
    func montrerLaCopie() {
        guard fil == nil, let lu: Lu<Conversation> = client.enCache(route) else { return }
        fil = FilMessages(lu.valeur)
        recue = lu.date
    }

    func charger() async {
        demande += 1
        let mienne = demande
        lectures += 1
        defer {
            lectures -= 1
            if lectures == 0 { entreTemps = [] }
        }
        do {
            let flux: AsyncThrowingStream<Lu<Conversation>, Error> = client.lire(route, [:])
            for try await lu in flux {
                horsLigne = lu.horsLigne
                guard mienne >= appliquee, lu.date > recue else { continue }
                appliquee = mienne
                recue = lu.date
                withAnimation(fil == nil ? nil : .snappy) {
                    if fil == nil { fil = FilMessages(lu.valeur) }
                    fil?.relire(lu.valeur, entreTemps: entreTemps)
                }
                messages.confirmer(lu.valeur.messages)
                marquerLu()
            }
            erreur = nil
        } catch is CancellationError {
            return
        } catch {
            messages.session.noter(error)
            if case ErreurSurvol.refus(code: 404, message: _) = error {
                messages.oublierLaCopie(route)
                partie = true
            } else if fil == nil {
                erreur = (error as? ErreurSurvol) ?? .illisible
            }
        }
    }

    func chargerLesAnciens() async {
        guard !anciensEnCours, let premier = fil?.messages.first?.id else { return }
        anciensEnCours = true
        await messages.tenter { client in
            let flux: AsyncThrowingStream<Lu<Conversation>, Error> = client.lire(self.route, ["before": String(premier)])
            for try await lu in flux { self.fil?.ajouterAnciens(lu.valeur, avant: premier) }
        }
        // Le temps que la liste se pose : tant que c'est vrai, l'écran garde sa place par le bas.
        try? await Task.sleep(for: .milliseconds(100))
        anciensEnCours = false
    }

    // MARK: Ce que dit le canal

    func recevoir(_ message: Message) {
        guard message.conversation == id else { return }
        if lectures > 0 { entreTemps.append(message) }
        withAnimation(.snappy) { _ = fil?.recevoir(message) }
        if let auteur = message.author?.id { finirDEcrire(auteur) }
        marquerLu()
    }

    func lu(par compte: Int, jusqua: Int) { withAnimation(.snappy) { fil?.lu(par: compte, jusqua: jusqua) } }

    func ecrit(_ compte: Int, _ nom: String) {
        withAnimation(.snappy) { ecrivent[compte] = nom }
        minuteurs[compte]?.cancel()
        minuteurs[compte] = Task {
            try? await Task.sleep(for: .seconds(5))
            if !Task.isCancelled { finirDEcrire(compte) }
        }
    }

    private func finirDEcrire(_ compte: Int) {
        minuteurs.removeValue(forKey: compte)?.cancel()
        if ecrivent[compte] != nil { withAnimation(.snappy) { ecrivent[compte] = nil } }
    }

    /// Seulement ce qui est vraiment à l'écran. Le serveur n'en dit rien aux autres si « Lu » est coupé.
    func marquerLu() {
        guard visible, enBas, moi != 0, let jusqua = fil?.aLire(par: moi), jusqua > luEnvoye else { return }
        luEnvoye = jusqua
        messages.marquerLue(id)
        Task {
            do {
                let _: Vide = try await client.ecrire(.post, "\(route)/read", ["up_to": jusqua])
                messages.relireLaListe()
            } catch {
                messages.session.noter(error)
                luEnvoye = 0
            }
        }
    }

    // MARK: Écrire

    var peutEnvoyer: Bool { !texte.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    func reprendreLeBrouillon() {
        if modifie == nil { texte = messages.file.brouillon(id) }
    }

    private func saisir() {
        // La modification d'un message n'est pas un brouillon : le vrai attend dans la file.
        guard modifie == nil, texte != messages.file.brouillon(id) else { return }
        messages.noter(brouillon: texte, id)
        guard !texte.isEmpty, Date().timeIntervalSince(dernierEcrit) > 3 else { return }
        dernierEcrit = Date()
        messages.direQueJecris(dans: id)
    }

    func repondre(a message: Message) {
        // Un glissement part si vite : il n'efface pas une modification déjà tapée.
        if let modifie, texte != modifie.text {
            messages.avis = Avis(texte: "Enregistre ou annule d’abord ta modification.", sorte: .echec)
            return
        }
        annulerLaPreparation()
        withAnimation(.snappy) {
            reponse = CitationMessage(id: message.id, name: message.author?.name ?? "Compte supprimé", text: String(message.text.prefix(140)))
        }
    }

    func modifier(_ message: Message) {
        withAnimation(.snappy) {
            reponse = nil
            modifie = message
        }
        texte = message.text
    }

    /// Ni réponse ni modification ; le brouillon d'avant revient.
    func annulerLaPreparation() {
        if reponse != nil { withAnimation(.snappy) { reponse = nil } }
        guard modifie != nil else { return }
        texte = messages.file.brouillon(id)
        withAnimation(.snappy) { modifie = nil }
    }

    func envoyer() async {
        guard peutEnvoyer else { return }
        let net = texte.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let modifie else {
            withAnimation(.snappy) {
                messages.envoyer(net, a: id, reponse: reponse)
                reponse = nil
            }
            texte = ""
            return
        }
        annulerLaPreparation()
        await corriger(modifie, net)
    }

    private func corriger(_ message: Message, _ net: String) async {
        var change = message
        change.text = net
        change.edited = true
        let fait = await agir(change, avant: message) { try await $0.ecrire(.patch, "/messaging/messages/\(message.id)", ["text": net]) }
        guard !fait, messages.session.etat == .connectee else { return }
        if visible, texte.isEmpty, modifie == nil {
            modifier(message)
            texte = net
        } else {
            // La saisie sert à autre chose, ou l'écran est parti : l'avis garde la correction.
            messages.avis = Avis(
                texte: messages.avis?.texte ?? "Ta correction n’est pas partie.", sorte: .echec,
                action: Avis.Action(titre: "Réessayer") { Task { await self.corriger(message, net) } }
            )
        }
    }

    /// Un envoi refusé revient dans la saisie, sous ce qui y est déjà.
    func reprendre(_ envoi: EnvoiMessage) {
        annulerLaPreparation()
        messages.renoncer(envoi)
        texte = texte.isEmpty ? envoi.text : "\(texte)\n\(envoi.text)"
        reponse = envoi.reply_to
    }

    // MARK: Agir sur un message

    /// `nil` retire ma réaction.
    func reagir(_ message: Message, _ emoji: String?) async {
        reactionsPosees += 1
        await agir(message.reagi(emoji, par: moi), avant: message) { try await $0.ecrire(.put, "/messaging/messages/\(message.id)/reaction", ["emoji": emoji]) }
    }

    func supprimer(_ message: Message) async {
        if modifie?.id == message.id { annulerLaPreparation() }
        var change = message
        change.text = ""
        change.reactions = []
        change.deleted = true
        let efface = change
        await agir(efface, avant: message) {
            try await $0.supprimer("/messaging/messages/\(message.id)")
            return efface
        }
    }

    /// Le changement se voit tout de suite ; un refus remet le message d'avant, et se dit.
    @discardableResult
    private func agir(_ change: Message, avant: Message, _ appel: @MainActor (ClientAPI) async throws -> Message) async -> Bool {
        recevoir(change)
        guard let rendu = await messages.tenter(appel) else {
            recevoir(avant)
            return false
        }
        recevoir(rendu)
        return true
    }

    // MARK: La conversation

    func taire(_ oui: Bool) async {
        fil?.taire(oui)
        await messages.tenter { let _: Vide = try await $0.ecrire(.post, "\(self.route)/mute", ["muted": oui]) }
        await charger()
        messages.relireLaListe()
    }

    func quitter() async {
        let fait: Vide? = await messages.tenter { try await $0.ecrire(.post, "\(self.route)/leave", Vide()) }
        guard fait != nil else { return }
        messages.oublierLaCopie(route)
        partie = true
        messages.relireLaListe()
    }

    /// Dans une conversation à deux : l'autre, tant que son compte existe.
    var autre: MembreConversation? {
        guard let conversation = fil?.conversation, !conversation.groupe else { return nil }
        return conversation.members.first { $0.id != moi }
    }

    func debloquer() async {
        guard let autre else { return }
        await messages.tenter { try await $0.supprimer("/blocks/\(autre.id)") }
        await charger()
    }

    // MARK: Liens

    func ouvrirNote(_ id: Int) async -> ResumeNote? {
        await messages.tenter { client -> ResumeNote? in
            var note: Note?
            let flux: AsyncThrowingStream<Lu<Note>, Error> = client.lire("/notes/\(id)", [:])
            for try await lu in flux { note = lu.valeur }
            return note?.resume
        } ?? nil
    }
}
