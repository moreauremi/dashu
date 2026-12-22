// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "SurvolKit",
    platforms: [.iOS("26.0"), .macOS(.v14)],
    products: [.library(name: "SurvolKit", targets: ["SurvolKit"])],
    targets: [
        // Essai/ : les JSON de TransportEssai (écrits au lot S2).
        .target(name: "SurvolKit", resources: [.copy("Essai")]),
        .testTarget(name: "SurvolKitTests", dependencies: ["SurvolKit"]),
    ]
)
