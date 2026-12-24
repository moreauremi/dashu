import SwiftUI

extension View {
    /// Ce qui défile s'efface juste au-dessus de cette barre, au lieu d'être tranché net.
    func fonduAuDessus() -> some View {
        overlay(alignment: .top) {
            LinearGradient(colors: [Jeton.fond.opacity(0), Jeton.fond], startPoint: .top, endPoint: .bottom)
                .frame(height: 24)
                .offset(y: -24)
                .allowsHitTesting(false)
        }
    }
}
