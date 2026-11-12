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
    // If a sideload signature lacks App Groups, keep the app functional using
    // its private protected container. The widget cannot use that fallback.
    private static var storageDirectory: URL? {
        if let shared = directory { return shared }
        guard Bundle.main.object(forInfoDictionaryKey: "NSExtension") == nil,
              let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first else { return nil }
        let url = base.appendingPathComponent("GlassEnergy", isDirectory: true)
        try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }
    static func loadCloudConfig() -> CloudConfig? {
        guard let directory = storageDirectory, let data = try? Data(contentsOf: directory.appendingPathComponent("cloud.json")),
              let config = try? JSONDecoder().decode(CloudConfig.self, from: data).validated() else { return nil }
        return config
    }
    static func loadCloudProfiles() -> [CloudProfile] {
        if let directory = storageDirectory,
           let data = try? Data(contentsOf: directory.appendingPathComponent("servers.json")),
           let profiles = try? JSONDecoder().decode([CloudProfile].self, from: data) { return profiles.sorted { $0.lastUsed > $1.lastUsed } }
        // Migrate the server already stored by 0.2 without asking for its code again.
        if let config = loadCloudConfig() { return [CloudProfile(name: "Мой сервер", config: config, lastUsed: .distantPast)] }
        return []
    }
    private static func writeCloudProfiles(_ profiles: [CloudProfile]) throws {
        guard let directory = storageDirectory else { throw StoreError.groupUnavailable }
        try JSONEncoder().encode(profiles).write(to: directory.appendingPathComponent("servers.json"), options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }
    static func saveCloudConfig(_ config: CloudConfig, name: String? = nil) throws {
        guard let directory = storageDirectory else { throw StoreError.groupUnavailable }
        var profiles = loadCloudProfiles()
        CloudProfiles.remember(&profiles, config: try config.validated(), name: name)
        try JSONEncoder().encode(config.validated()).write(to: directory.appendingPathComponent("cloud.json"), options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
        try writeCloudProfiles(profiles)
    }
    static func renameCloudProfile(_ profile: CloudProfile, name: String) throws {
        var profiles = loadCloudProfiles()
        if let index = profiles.firstIndex(where: { $0.id == profile.id }) {
            let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
            if !name.isEmpty { profiles[index].name = String(name.prefix(64)) }
        }
        try writeCloudProfiles(profiles)
    }
    static func deleteCloudProfile(_ profile: CloudProfile) throws {
        let profiles = loadCloudProfiles().filter { $0.id != profile.id }
        if loadCloudConfig()?.url == profile.config.url, let directory = storageDirectory {
            try FileManager.default.removeItem(at: directory.appendingPathComponent("cloud.json"))
        }
        try writeCloudProfiles(profiles)
    }
    static func disableCloud() {
        guard var config = loadCloudConfig() else { return }
        config.enabled = false; try? saveCloudConfig(config)
    }
    static func load() -> EnergySnapshot? {
        guard let directory = storageDirectory, let data = try? Data(contentsOf: directory.appendingPathComponent("snapshot.json")) else { return nil }
        return try? JSONDecoder().decode(EnergySnapshot.self, from: data)
    }
    static func save(_ snapshot: EnergySnapshot) throws {
        guard let directory = storageDirectory else { throw StoreError.groupUnavailable }
        let data = try JSONEncoder().encode(snapshot)
        try data.write(to: directory.appendingPathComponent("snapshot.json"), options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }
    enum StoreError: LocalizedError {
        case groupUnavailable
        var errorDescription: String? { "Общее хранилище виджета недоступно. Проверьте подпись App Groups у приложения и расширения." }
    }
}
