import Foundation

// Match this identifier in both targets and both entitlement files before signing.
enum SharedStore {
    // AltStore may rename the group while signing. Prefer the actual embedded
    // provisioning profile's group over the source project's default identifier.
    // iOS validates the profile on installation; this only reads its group list.
    static var directory: URL? {
        var candidates: [String] = []
        if let url = Bundle.main.url(forResource: "embedded", withExtension: "mobileprovision"),
           let profile = try? Data(contentsOf: url),
           let start = profile.range(of: Data("<?xml".utf8))?.lowerBound,
           let end = profile.range(of: Data("</plist>".utf8), in: start..<profile.endIndex)?.upperBound,
           let plist = try? PropertyListSerialization.propertyList(from: profile.subdata(in: start..<end), format: nil) as? [String: Any],
           let entitlements = plist["Entitlements"] as? [String: Any],
           let groups = entitlements["com.apple.security.application-groups"] as? [String] {
            candidates = groups.filter { $0.lowercased().contains("glassenergy") }
        }
        candidates.append(Bundle.main.object(forInfoDictionaryKey: "GlassEnergyAppGroup") as? String ?? "group.com.glassenergy.home")
        for group in candidates {
            if let url = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group) { return url }
        }
        return nil
    }
    static func load() -> EnergySnapshot? {
        guard let directory, let data = try? Data(contentsOf: directory.appendingPathComponent("snapshot.json")) else { return nil }
        return try? JSONDecoder().decode(EnergySnapshot.self, from: data)
    }
    static func save(_ snapshot: EnergySnapshot) throws {
        guard let directory else { throw StoreError.groupUnavailable }
        let data = try JSONEncoder().encode(snapshot)
        try data.write(to: directory.appendingPathComponent("snapshot.json"), options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }
    enum StoreError: LocalizedError {
        case groupUnavailable
        var errorDescription: String? { "Общее хранилище виджета недоступно. Проверьте подпись App Groups у приложения и расширения." }
    }
}
