// swift-tools-version: 5.9
import PackageDescription
let package = Package(name: "EnergyCore", products: [.library(name: "EnergyCore", targets: ["EnergyCore"])], targets: [
    .target(name: "EnergyCore", path: "Shared", exclude: ["EnergyViews.swift", "SharedStore.swift", "CloudClient.swift", "OutageActivityAttributes.swift", "OutageActivityViews.swift"], sources: ["EnergySnapshot.swift", "Modbus.swift", "CloudConfig.swift", "GridEventMonitor.swift"]),
    .testTarget(name: "EnergyCoreTests", dependencies: ["EnergyCore"], path: "Tests")
])
