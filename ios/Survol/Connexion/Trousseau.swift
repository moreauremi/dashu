import Foundation
import Security
import SurvolKit

/// Les jetons dans le trousseau : lisibles après le premier déverrouillage, sur cet iPhone seulement,
/// jamais synchronisés (exigence 7). Le jeton d'accès, lui, ne quitte pas la mémoire de `ClientAPI`.
struct Trousseau: Coffre {
    struct Erreur: Error { let code: OSStatus }

    func lire(_ e: Entree) throws -> String? {
        var requete = Self.element(e)
        requete[kSecReturnData] = true
        requete[kSecMatchLimit] = kSecMatchLimitOne
        var resultat: CFTypeRef?
        let code = SecItemCopyMatching(requete as CFDictionary, &resultat)
        if code == errSecItemNotFound { return nil }
        guard code == errSecSuccess, let octets = resultat as? Data else { throw Erreur(code: code) }
        return String(data: octets, encoding: .utf8)
    }

    func ecrire(_ jeton: String?, _ e: Entree) throws {
        guard let jeton else {
            let code = SecItemDelete(Self.element(e) as CFDictionary)
            guard code == errSecSuccess || code == errSecItemNotFound else { throw Erreur(code: code) }
            return
        }
        let valeurs = Self.valeurs(jeton)
        var code = SecItemUpdate(Self.element(e) as CFDictionary, valeurs as CFDictionary)
        if code == errSecItemNotFound {
            let ajout = Self.element(e).merging(valeurs) { _, nouveau in nouveau }
            code = SecItemAdd(ajout as CFDictionary, nil)
        }
        guard code == errSecSuccess else { throw Erreur(code: code) }
    }

    /// Le trousseau survit à la suppression de l'app : on le vide au premier lancement après une installation.
    func vider() {
        for e in [Entree.renouvellement, .aRevoquer] { try? ecrire(nil, e) }
    }

    static func element(_ e: Entree) -> [CFString: Any] {
        [
            kSecClass: kSecClassGenericPassword,
            kSecAttrService: "dev.survol.app",
            kSecAttrAccount: e.rawValue,
            kSecAttrSynchronizable: false,
        ]
    }

    static func valeurs(_ jeton: String) -> [CFString: Any] {
        [
            kSecValueData: Data(jeton.utf8),
            kSecAttrAccessible: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
        ]
    }
}
