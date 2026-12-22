// Le carré qu'on garde d'une photo : un zoom et un centre, toujours dans l'image.

import CoreGraphics
import Foundation

public struct Cadrage: Equatable, Sendable {
    public static let zooms: ClosedRange<CGFloat> = 1...4

    public let image: CGSize
    public private(set) var zoom: CGFloat = 1
    public private(set) var centre: CGPoint

    /// Au départ : le plus grand carré, au milieu.
    public init(image: CGSize) {
        self.image = image
        centre = CGPoint(x: image.width / 2, y: image.height / 2)
    }

    /// Le côté du carré gardé, dans l'image.
    public var cote: CGFloat { min(image.width, image.height) / zoom }

    public var carre: CGRect { CGRect(x: centre.x - cote / 2, y: centre.y - cote / 2, width: cote, height: cote) }

    public mutating func zoomer(_ voulu: CGFloat) {
        zoom = min(max(voulu, Self.zooms.lowerBound), Self.zooms.upperBound)
        borner()
    }

    /// Le doigt a glissé de `dx`, `dy` dans un cadre affiché de côté `cadre` : la photo suit le doigt.
    public mutating func glisser(dx: CGFloat, dy: CGFloat, cadre: CGFloat) {
        guard cadre > 0 else { return }
        centre.x -= dx * cote / cadre
        centre.y -= dy * cote / cadre
        borner()
    }

    private mutating func borner() {
        centre.x = min(max(centre.x, cote / 2), image.width - cote / 2)
        centre.y = min(max(centre.y, cote / 2), image.height - cote / 2)
    }
}
