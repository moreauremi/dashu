import SwiftUI

/// N'apparaît que si l'attente dure.
struct ApresUnDelai: ViewModifier {
    let millisecondes: Int
    @State private var visible = false

    func body(content: Content) -> some View {
        content
            .opacity(visible ? 1 : 0)
            .task {
                try? await Task.sleep(for: .milliseconds(millisecondes))
                visible = true
            }
    }
}

/// Une roue, seulement si l'attente se sent.
struct AttenteDiscrete: View {
    var body: some View {
        ProgressView()
            .accessibilityLabel("Chargement")
            .modifier(ApresUnDelai(millisecondes: 400))
    }
}
