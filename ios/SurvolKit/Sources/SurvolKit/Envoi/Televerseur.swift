// L'envoi d'un fichier en morceaux (`POST /files/uploads`, puis `PUT /files/uploads/{id}?offset=`), avec reprise :
// le serveur garde les octets reçus ; « où en est-il ? » se demande en envoyant un `offset` impossible (il répond 409
// avec `received` avant de lire le corps). Un envoi coupé reprend donc sans renvoyer ce qui est arrivé.

import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

public enum ReponseMorceau: Sendable, Equatable {
    /// Morceau reçu ; octets reçus jusqu'ici.
    case recu(Int)
    /// Dernier morceau : le fichier est rangé.
    case termine(Fichier)
    /// Ce n'était pas le morceau attendu : reprendre à cet octet.
    case attendu(Int)
}

/// Les deux appels d'un envoi. `ClientAPI` les fait pour de bon ; les tests les jouent.
public protocol ServeurEnvoi: Sendable {
    func ouvrirEnvoi(_ demande: NouvelEnvoi) async throws -> EnvoiOuvert
    func envoyerMorceau(_ envoi: String, offset: Int, octets: Data) async throws -> ReponseMorceau
}

public enum ErreurEnvoi: Error, Equatable {
    /// Le fichier à envoyer a disparu ou a changé de taille depuis qu'on l'a choisi.
    case fichierIllisible
    /// Tout est parti, et le serveur ne connaît plus l'envoi : il a sans doute rangé le fichier, sans que sa réponse arrive.
    case peutEtreArrive
    /// Le serveur n'avance plus (réponses incohérentes).
    case bloque
}

public struct Televerseur: Sendable {
    /// 8 Mio : peu de mémoire, et une coupure ne coûte jamais plus de 8 Mio. Le serveur accepte 64 Mio au plus.
    public static let morceauParDefaut = 8 * 1024 * 1024

    private let serveur: any ServeurEnvoi
    private let morceau: Int
    private let attentes: [Duration]

    /// `attentes` : les pauses avant chaque nouvel essai d'un morceau quand le réseau ou le serveur manque ; ensuite l'erreur
    /// part vers l'écran, qui propose « Reprendre » (et reprend seul au retour du réseau).
    public init(serveur: any ServeurEnvoi, morceau: Int = Televerseur.morceauParDefaut,
                attentes: [Duration] = [.seconds(1), .seconds(3), .seconds(8)]) {
        self.serveur = serveur
        self.morceau = max(1, morceau)
        self.attentes = attentes
    }

    /// Envoie (ou reprend) un fichier ; rend le fichier rangé. `ouvert` reçoit l'identifiant de l'envoi dès qu'il existe
    /// chez le serveur, pour le garder au journal. `finPartie` est appelé juste avant le dernier morceau. `progression` reçoit les octets reçus par le serveur.
    public func envoyer(_ envoi: EnvoiEnAttente, depuis source: URL,
                        ouvert: @Sendable (String) -> Void,
                        finPartie: @Sendable () -> Void = {},
                        progression: @Sendable (Int) -> Void) async throws -> Fichier {
        let taille = envoi.taille
        var identifiant = envoi.upload
        var offset = 0
        var taillePermise = morceau

        if let id = identifiant {
            // Reprise : où le serveur en est-il ? `nil` : cet envoi n'existe plus chez lui (abandonné après 24 h), on recommence.
            switch try await sonder(id, taille) {
            case .attendu(let recus)?: offset = recus
            case .termine(let fichier)?:
                // Tout était arrivé, seule la réponse s'était perdue : rien ne repart.
                progression(taille)
                return fichier
            case .recu?: throw ErreurSurvol.illisible
            case nil:
                guard envoi.fini != true else { throw ErreurEnvoi.peutEtreArrive }
                identifiant = nil
            }
        }
        if identifiant == nil {
            let o = try await avecReprises { try await serveur.ouvrirEnvoi(NouvelEnvoi(name: envoi.nom, size: taille, space: envoi.dossier == nil ? envoi.espace : nil, folder: envoi.dossier)) }
            identifiant = o.upload
            taillePermise = max(1, min(morceau, o.chunk_max))
            ouvert(o.upload)
        }
        guard let id = identifiant else { throw ErreurEnvoi.bloque }
        progression(offset)

        let lecteur: FileHandle
        do { lecteur = try FileHandle(forReadingFrom: source) } catch { throw ErreurEnvoi.fichierIllisible }
        defer { try? lecteur.close() }

        var sansProgres = 0
        while true {
            try Task.checkCancellation()
            let octets: Data
            do {
                try lecteur.seek(toOffset: UInt64(offset))
                octets = try lecteur.read(upToCount: min(taillePermise, max(0, taille - offset))) ?? Data()
            } catch { throw ErreurEnvoi.fichierIllisible }
            // Un fichier plus court que prévu : on ne l'enverra jamais en entier.
            if octets.isEmpty, offset < taille { throw ErreurEnvoi.fichierIllisible }

            let fin = offset + octets.count >= taille
            if fin { finPartie() }
            let reponse: ReponseMorceau
            do {
                reponse = try await avecReprises { try await serveur.envoyerMorceau(id, offset: offset, octets: octets) }
            } catch ErreurSurvol.refus(code: 404, message: _) where fin {
                throw ErreurEnvoi.peutEtreArrive
            }
            switch reponse {
            case .termine(let fichier):
                progression(taille)
                return fichier
            case .recu(let n):
                guard n > offset || (taille == 0) else { throw ErreurEnvoi.bloque }
                sansProgres = 0
                offset = n
                progression(n)
            case .attendu(let n):
                // Le serveur sait où il en est : on reprend là. Trois fois de suite sans avancer : il y a un défaut.
                sansProgres += 1
                guard sansProgres < 3, n <= taille else { throw ErreurEnvoi.bloque }
                offset = n
                progression(n)
            }
        }
    }

    /// Où en est cet envoi (`attendu`), le fichier s'il est déjà rangé (`termine`), ou `nil` si le serveur ne le connaît plus (404).
    func sonder(_ id: String, _ taille: Int) async throws -> ReponseMorceau? {
        do {
            // Aucun `offset` ne vaut `taille + 1` côté serveur : il répond 409 avec `received`, sans lire le corps.
            return try await avecReprises { try await serveur.envoyerMorceau(id, offset: taille + 1, octets: Data()) }
        } catch ErreurSurvol.refus(code: 404, message: _) {
            return nil
        }
    }

    private func avecReprises<T: Sendable>(_ travail: () async throws -> T) async throws -> T {
        var essai = 0
        while true {
            do {
                return try await travail()
            } catch let erreur as ErreurSurvol where erreur.serveurInjoignable && essai < attentes.count {
                try await Task.sleep(for: attentes[essai])
                essai += 1
            }
        }
    }
}

// MARK: ClientAPI fait les appels

extension ClientAPI: ServeurEnvoi {
    public func ouvrirEnvoi(_ demande: NouvelEnvoi) async throws -> EnvoiOuvert {
        try await ecrire(.post, "/files/uploads", demande)
    }

    public func envoyerMorceau(_ envoi: String, offset: Int, octets: Data) async throws -> ReponseMorceau {
        let (code, corps) = try await envoyerOctets(.put, "/files/uploads/\(envoi)", ["offset": String(offset)], octets,
                                                    type: "application/octet-stream")
        struct Recu: Decodable { let received: Int }
        switch code {
        case 200:
            guard let r = try? JSONDecoder().decode(Recu.self, from: corps) else { throw ErreurSurvol.illisible }
            return .recu(r.received)
        case 201:
            guard let f = try? JSONDecoder().decode(Fichier.self, from: corps) else { throw ErreurSurvol.illisible }
            return .termine(f)
        case 409:
            guard let r = try? JSONDecoder().decode(Recu.self, from: corps) else { throw ErreurSurvol.conflit }
            return .attendu(r.received)
        default:
            throw Self.erreur(code, corps)
        }
    }
}
