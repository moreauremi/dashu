import Foundation
import SurvolKit
import Testing

@testable import Survol

struct MessagesTests {
    private let serveur = URL(string: "https://app.survol.dev")!

    private func liens(_ texte: String) -> [String] {
        LiensMessage.texte(texte, serveur: serveur).runs.compactMap { $0.link?.absoluteString }
    }

    @Test func seulesLesNotesEtLesFichiersDeSurvolSontDesLiens() {
        #expect(liens("Voilà https://app.survol.dev/notes/12 et https://app.survol.dev/e/ecole/files/3") == [
            "https://app.survol.dev/notes/12", "https://app.survol.dev/e/ecole/files/3",
        ])
        #expect(liens("https://exemple.fr/notes/12 https://app.survol.dev/app/connexion?defi=x https://app.survol.dev/settings").isEmpty)
        #expect(liens("tel:0600000000").isEmpty)
        let rendu = LiensMessage.texte("a https://app.survol.dev/notes/12 b https://exemple.fr", serveur: serveur)
        #expect(String(rendu.characters) == "a Note de Survol b https://exemple.fr")
    }

    @Test func uneAdresseCoupeeParLeServeurNeSAffichePas() {
        let debut = String(repeating: "x", count: 119) + " "
        #expect(LiensMessage.apercu(debut + "https://app.survol.d", serveur: serveur) == debut + "…")
        #expect(LiensMessage.apercu("https://app.survol.dev/notes/12", serveur: serveur) == "Note de Survol")
    }

    /// Le jeton reste dans l'en-tête, et ne part jamais en clair.
    @Test func leCanalNEstOuvertQuEnChiffre() throws {
        var requete = URLRequest(url: try #require(URL(string: "https://app.survol.dev/api/app/v1/messaging/live")))
        requete.setValue("Bearer x", forHTTPHeaderField: "Authorization")
        let directe = try #require(CanalDirect.enDirect(requete))
        #expect(directe.url?.absoluteString == "wss://app.survol.dev/api/app/v1/messaging/live")
        #expect(directe.value(forHTTPHeaderField: "Authorization") == "Bearer x")
        requete.url = URL(string: "http://app.survol.dev/")
        #expect(CanalDirect.enDirect(requete) == nil)
    }
}

/// Sur les données d'essai : l'onglet s'ouvre quand le serveur a une messagerie, et un envoi arrive une seule fois.
@MainActor
struct ModeleMessagesTests {
    private func session(_ transport: any Transport) throws -> Session {
        Session(
            serveur: try #require(URL(string: "https://essai.invalid")), transport: transport,
            coffre: CoffreMemoire(renouvellement: "essai"),
            cache: Cache(dossier: URL.temporaryDirectory.appending(path: UUID().uuidString)), essai: true
        )
    }

    @Test func laMessagerieAllumeeDeverrouilleLOnglet() async throws {
        let session = try session(TransportEssai())
        let espaces = EspaceActif(session: session)
        let modele = ModeleMessages(session: session, espaces: espaces)
        #expect(espaces.coupes.contains("messages"))
        await modele.charger()
        #expect(!espaces.coupes.contains("messages"))
        #expect(modele.nonLus == 4)
        #expect(modele.demandes?.received.count == 1)
        #expect(modele.invitations.count == 1)
    }

    @Test func eteinteElleNeSeMontrePas() async throws {
        let session = try session(SansMessagerie())
        let espaces = EspaceActif(session: session)
        let modele = ModeleMessages(session: session, espaces: espaces)
        await modele.charger()
        #expect(!espaces.messagerie)
        #expect(modele.erreur == nil)
    }

    @Test func unMessageEnvoyeEntreDansLeFilEtQuitteLaFile() async throws {
        let session = try session(TransportEssai())
        let modele = ModeleMessages(session: session, espaces: EspaceActif(session: session))
        let conversation = ModeleConversation(id: 1, messages: modele)
        modele.ouverte = conversation
        await conversation.charger()
        let avant = conversation.fil?.messages.count ?? 0
        conversation.texte = "  Bonjour  "
        await conversation.envoyer()
        #expect(conversation.texte.isEmpty)
        for _ in 0..<200 where !modele.file.vide { try await Task.sleep(for: .milliseconds(10)) }
        #expect(modele.file.vide)
        #expect(conversation.fil?.messages.count == avant + 1)
        #expect(conversation.fil?.messages.last?.text == "Bonjour")
    }

    /// Retiré, l'accord ferme tout sans perdre un message ; redonné, la liste revient, et rien ne part tout seul.
    @Test func sansAccordRienNeSeLitNiNePart() async throws {
        let session = try session(TransportEssai())
        let modele = ModeleMessages(session: session, espaces: EspaceActif(session: session))
        await modele.charger()
        #expect(modele.accord == nil)

        try await session.client.supprimer("/messaging/agreement")
        await modele.charger()
        #expect(modele.accord?.decline != nil)
        #expect(await modele.refuser() == nil)
        let accord = try #require(modele.accord)
        #expect(accord.decline == nil, "refusé : on peut encore accepter, sans bouton de refus")
        #expect(modele.liste.isEmpty)
        #expect(modele.nonLus == 0)
        modele.envoyer("Bonjour", a: 1, reponse: nil)
        await modele.charger()
        #expect(modele.envois.first?.refus != nil)

        #expect(await modele.accepter(accord) == nil)
        #expect(modele.accord == nil)
        #expect(!modele.liste.isEmpty)
        #expect(modele.envois.first?.etat == .echec, "à la personne de dire si elle le renvoie")
    }

    @Test func uneDemandeAccepteeOuvreLaConversation() async throws {
        let session = try session(TransportEssai())
        let modele = ModeleMessages(session: session, espaces: EspaceActif(session: session))
        await modele.charger()
        let demande = try #require(modele.demandes?.received.first)
        let conversation = await modele.repondre(a: demande, accepter: true)
        #expect(conversation != nil)
        #expect(modele.demandes?.received.isEmpty == true)
        #expect(modele.nonLus == 3)
    }

    /// Un `@nom` inconnu et un vrai donnent la même réponse ; quelqu'un à qui l'on peut déjà écrire ouvre la conversation.
    @Test func demanderNApprendRien() async throws {
        let session = try session(TransportEssai())
        let modele = ModeleMessages(session: session, espaces: EspaceActif(session: session))
        await modele.charger()
        #expect(try await modele.demander("personne.ici") == nil)
        #expect(try await modele.demander("hugo.lambert") == 1)
        await modele.recevoirDesDemandes(false)
        #expect(modele.demandes?.enabled == false)
        #expect(modele.demandes?.sent.map(\.username) == ["personne.ici"])
    }

    @Test func modifierRendLeBrouillonDAvant() async throws {
        let session = try session(TransportEssai())
        let modele = ModeleMessages(session: session, espaces: EspaceActif(session: session))
        let conversation = ModeleConversation(id: 1, messages: modele)
        await conversation.charger()
        conversation.texte = "à moitié"
        conversation.modifier(try #require(conversation.fil?.messages.last))
        #expect(conversation.texte != "à moitié")
        conversation.annulerLaPreparation()
        #expect(conversation.texte == "à moitié")
    }

    @Test func repondreNEffacePasUneModificationTapee() async throws {
        let session = try session(TransportEssai())
        let modele = ModeleMessages(session: session, espaces: EspaceActif(session: session))
        let conversation = ModeleConversation(id: 1, messages: modele)
        await conversation.charger()
        let message = try #require(conversation.fil?.messages.last)
        conversation.modifier(message)
        conversation.texte = "corrigé"
        conversation.repondre(a: message)
        #expect(conversation.texte == "corrigé")
        #expect(conversation.modifie?.id == message.id)
        #expect(conversation.reponse == nil)
        #expect(modele.avis?.sorte == .echec, "l'app dit pourquoi")

        conversation.texte = message.text
        conversation.repondre(a: message)
        #expect(conversation.modifie == nil, "rien de tapé : la réponse prend la place")
        #expect(conversation.reponse?.id == message.id)
    }
}

/// Un serveur dont la messagerie est éteinte : 404 partout.
private struct SansMessagerie: Transport {
    func envoyer(_ r: URLRequest) async throws -> (Data, HTTPURLResponse) {
        let jeton = r.url?.path() == "/app/jeton"
        let corps = jeton ? #"{"acces":"a","renouvellement":"r","expire_dans":3600}"# : #"{"error":"introuvable"}"#
        guard let url = r.url, let reponse = HTTPURLResponse(url: url, statusCode: jeton ? 200 : 404, httpVersion: nil, headerFields: nil)
        else { throw URLError(.badURL) }
        return (Data(corps.utf8), reponse)
    }
}
