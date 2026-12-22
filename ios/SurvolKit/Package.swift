// swift-tools-version: 6.0
import PackageDescription

// Le cœur de l'app, sans interface (lot K). Il se teste sous Linux comme sous macOS.
let package = Package(
    name: "SurvolKit",
    platforms: [.iOS("26.0"), .macOS(.v14)],
    products: [.library(name: "SurvolKit", targets: ["SurvolKit"])],
    targets: [
        .target(name: "SurvolKit"),
        .testTarget(name: "SurvolKitTests", dependencies: ["SurvolKit"]),
    ]
)
