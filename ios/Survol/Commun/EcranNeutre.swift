import SwiftUI

/// Le logo de l'app, et rien d'autre (sélecteur d'apps : `Rideau` ; trousseau fermé : `Porte`). Même image, même taille et
/// même place que l'écran de lancement (`UILaunchScreen`) : rien ne saute de l'un à l'autre.
struct EcranNeutre: View {
    var body: some View {
        ZStack {
            Jeton.fond
            Logo()
        }
        .ignoresSafeArea()
    }
}

/// L'aile et le nom dessiné : les tracés de `static/logo.svg`, sans rien de redessiné. Une image par thème, dans la couleur
/// du texte : l'écran de lancement ne sait pas teinter une image.
struct Logo: View {
    var body: some View { Image("logo").accessibilityLabel("Survol") }
}
