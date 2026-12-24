import LocalAuthentication

/// Face ID, Touch ID ou le code de l'iPhone, juste avant un geste grave : un iPhone déverrouillé posé sur une table
/// ne suffit pas pour supprimer un compte.
enum VerrouIPhone {
    enum Reponse: Sendable { case oui, non, sansCode }
    /// Remplaçable dans les tests.
    typealias Demande = @Sendable (String) async -> Reponse

    /// `raison` se lit sous Touch ID et sur l'écran du code. En mode d'essai, rien n'est demandé.
    static func demander(_ raison: String) async -> Reponse {
        guard !ModeEssai.actif else { return .oui }
        let contexte = LAContext()
        var erreur: NSError?
        guard contexte.canEvaluatePolicy(.deviceOwnerAuthentication, error: &erreur) else {
            return erreur?.code == LAError.Code.passcodeNotSet.rawValue ? .sansCode : .non
        }
        let reconnu = try? await contexte.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: raison)
        return reconnu == true ? .oui : .non
    }
}
