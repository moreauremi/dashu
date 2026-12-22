import SwiftUI

@main
struct SurvolApp: App {
    private let rideau = Rideau()
    @UIApplicationDelegateAdaptor(DelegueApp.self) private var delegue

    var body: some Scene {
        WindowGroup {
            Porte()
                // Les interrupteurs aussi : sinon le système les met en vert.
                .tint(.accentColor)
        }
    }
}
