// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "DeXMonitor",
    platforms: [
        .macOS(.v15)
    ],
    products: [
        .executable(name: "DeXMonitor", targets: ["DeXMonitorApp"]),
        .library(name: "CoreProtocol", targets: ["CoreProtocol"]),
        .library(name: "CoreDiscovery", targets: ["CoreDiscovery"]),
        .library(name: "CoreADB", targets: ["CoreADB"]),
        .library(name: "DeXMedia", targets: ["DeXMedia"]),
        .library(name: "CoreInput", targets: ["CoreInput"])
    ],
    targets: [
        .target(
            name: "CoreProtocol",
            dependencies: []
        ),
        .target(
            name: "CoreDiscovery",
            dependencies: []
        ),
        .target(
            name: "CoreADB",
            dependencies: ["CoreDiscovery"]
        ),
        .target(
            name: "DeXMedia",
            dependencies: ["CoreProtocol"]
        ),
        .target(
            name: "CoreInput",
            dependencies: ["CoreProtocol"]
        ),
        .executableTarget(
            name: "DeXMonitorApp",
            dependencies: [
                "CoreProtocol",
                "CoreDiscovery",
                "CoreADB",
                "DeXMedia",
                "CoreInput"
            ]
        ),
        .executableTarget(
            name: "DeXMonitorSelfTest",
            dependencies: ["CoreProtocol", "CoreInput", "DeXMedia"]
        )
    ]
)
