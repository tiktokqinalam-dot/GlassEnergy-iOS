// swift-tools-version: 5.9
import PackageDescription
let package = Package(name: "EnergyCore", products: [.library(name: "EnergyCore", targets: ["EnergyCore"])], targets: [
    .target(name: "EnergyCore", path: "Shared", exclude: ["EnergyViews.swift", "SharedStore.swift"], sources: ["EnergySnapshot.swift", "Modbus.swift"]),
    .testTarget(name: "EnergyCoreTests", dependencies: ["EnergyCore"], path: "Tests")
])
