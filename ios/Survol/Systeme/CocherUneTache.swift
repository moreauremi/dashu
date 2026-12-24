import AppIntents

/// Le rond d'une tâche, dans un widget. Compilé dans les deux cibles, lancé dans l'app seulement (`.main`, iOS 27) : elle seule a
/// le jeton. iPhone verrouillé, le système le refuse.
@available(iOS 27.0, *)
struct CocherUneTache: AppIntent {
    static let title: LocalizedStringResource = "Cocher une tâche"
    /// Un numéro de tâche ne dit rien à personne dans Raccourcis.
    static let isDiscoverable: Bool = false
    static let supportedModes: IntentModes = .background
    static let authenticationPolicy: IntentAuthenticationPolicy = .requiresLocalDeviceAuthentication
    static var allowedExecutionTargets: IntentExecutionTargets { .main }

    @Parameter(title: "Tâche")
    var tache: Int

    init() {}
    init(_ tache: Int) { self.tache = tache }

    @MainActor
    func perform() async throws -> some IntentResult {
        await Coche.envoyer(tache)
        return .result()
    }
}
