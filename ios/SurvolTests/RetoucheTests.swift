import Testing
import UIKit

@testable import Survol

@MainActor
struct RetoucheTests {
    /// La liste verticale, même au fond d'un défilement par pages ; jamais ce qui est caché ou tient à l'écran.
    @Test func trouveLaListeQuiDefile() {
        func defilement(_ hauteur: CGFloat) -> UIScrollView {
            let vue = UIScrollView(frame: CGRect(x: 0, y: 0, width: 300, height: 600))
            vue.contentSize = CGSize(width: 300, height: hauteur)
            return vue
        }
        let racine = UIView(), pages = defilement(600), liste = defilement(2000), cachee = defilement(2000)
        pages.isPagingEnabled = true
        cachee.isHidden = true
        pages.addSubview(liste)
        racine.addSubview(pages)
        racine.addSubview(cachee)
        #expect(Remontee.listes(dans: racine) == [liste])
    }
}
