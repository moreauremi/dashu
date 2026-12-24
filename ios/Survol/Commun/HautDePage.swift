import SwiftUI

extension View {
    /// Une liste sous un petit titre commence juste sous l'en-tête. À poser à côté de `navigationBarTitleDisplayMode(.inline)`.
    func hautDePage() -> some View { contentMargins(.top, 12, for: .scrollContent) }
}
