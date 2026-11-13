import Foundation

struct CloudConfig: Codable {
    var url: String
    var token: String
    var certificateSHA256: String
    var enabled: Bool = true
    func validated() throws -> CloudConfig {
        guard let endpoint = URL(string: url), endpoint.scheme?.lowercased() == "https",
              let host = endpoint.host, !host.isEmpty, endpoint.user == nil, endpoint.password == nil,
              endpoint.query == nil, endpoint.fragment == nil, endpoint.path == "/v1/snapshot",
              (32...256).contains(token.utf8.count), token.range(of: "^[A-Za-z0-9_-]+$", options: .regularExpression) != nil else {
            throw ProtocolError.invalid("Неверный код подключения к серверу")
        }
        let pin = certificateSHA256.lowercased().replacingOccurrences(of: ":", with: "")
        guard pin.count == 64, pin.range(of: "^[a-f0-9]+$", options: .regularExpression) != nil else {
            throw ProtocolError.invalid("В коде нет отпечатка сертификата сервера")
        }
        var config = self; config.certificateSHA256 = pin
        return config
    }
    static func parse(_ code: String) throws -> CloudConfig {
        let text = code.filter { !$0.isWhitespace }
        guard text.count <= 4096, text.hasPrefix("GLASS1.") else { throw ProtocolError.invalid("Вставьте код GLASS1 из установщика VPS") }
        var base64 = String(text.dropFirst(7)).replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        base64 += String(repeating: "=", count: (4-base64.count%4)%4)
        guard let data = Data(base64Encoded: base64) else { throw ProtocolError.invalid("Код подключения повреждён") }
        var config = try JSONDecoder().decode(Self.self, from: data).validated();config.enabled = true
        return config
    }
}
struct CloudPayload: Decodable {
    var schema_version: Int
    var timestamp: Double?
    var connected: Bool
    var fresh: Bool
    var values: [String: Double]
    var forecast: Forecast?
    struct Forecast: Decodable {
        var runtime_minutes: Double?
        var charge_minutes: Double?
        var runtime_scenario: Bool
        var charge_scenario: Bool
        var method: String?
        var matching_cycles: Int?
        var observed_hours: Double?
        var charge_complete: Bool?
    }
    func snapshot(now: Date = Date()) throws -> EnergySnapshot? {
        guard schema_version == 1 else { throw ProtocolError.invalid("Неподдерживаемая версия API сервера") }
        guard let timestamp else { return nil }
        guard timestamp.isFinite, timestamp > 0, timestamp <= now.timeIntervalSince1970+60,
              values.values.allSatisfy({ $0.isFinite }) else { throw ProtocolError.invalid("Некорректные показания сервера") }
        var snapshot = EnergySnapshot(timestamp: Date(timeIntervalSince1970: timestamp), values: values)
        snapshot.runtimeMinutes = forecast?.runtime_minutes.flatMap { $0.isFinite && $0 >= 0 ? $0 : nil }
        snapshot.chargeMinutes = forecast?.charge_minutes.flatMap { $0.isFinite && $0 >= 0 ? $0 : nil }
        snapshot.runtimeScenario = forecast?.runtime_scenario ?? true
        snapshot.chargeScenario = forecast?.charge_scenario ?? true
        if snapshot.gridSupportingHome || snapshot.lowPowerDischarge {
            snapshot.runtimeScenario = true
            snapshot.runtimeMinutes = nil
        }
        snapshot.cloudConnected = connected && fresh
        snapshot.forecastMethod = forecast?.method
        snapshot.matchingCycles = forecast?.matching_cycles
        snapshot.observedHours = forecast?.observed_hours
        snapshot.chargeComplete = forecast?.charge_complete
        return snapshot
    }
}

struct CloudProfile: Codable, Identifiable {
    var id: UUID = UUID()
    var name: String
    var config: CloudConfig
    var lastUsed: Date
}
enum CloudProfiles {
    static func remember(_ profiles: inout [CloudProfile], config: CloudConfig, name: String?, date: Date = Date()) {
        let name = name?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        if let index = profiles.firstIndex(where: { $0.config.url == config.url }) {
            profiles[index].config = config
            if config.enabled { profiles[index].lastUsed = date }
            if !name.isEmpty { profiles[index].name = String(name.prefix(64)) }
        } else {
            profiles.append(CloudProfile(name: name.isEmpty ? "Мой сервер" : String(name.prefix(64)), config: config, lastUsed: date))
        }
        profiles.sort { $0.lastUsed > $1.lastUsed }
    }
}


struct HistoryPoint: Decodable, Identifiable {
    var ts: Double
    var load: Double
    var pv: Double
    var grid: Double
    var battery: Double
    var voltage: Double
    var soc: Double?
    var id: Double { ts }
    var date: Date { Date(timeIntervalSince1970: ts) }
}
struct ServerHistory: Decodable {
    var schema_version: Int
    var resolution_seconds: Double
    var samples: [HistoryPoint]
    func validated() throws -> ServerHistory {
        guard schema_version == 1, (5...7200).contains(resolution_seconds), samples.count <= 3201,
              samples.allSatisfy({ p in [p.ts,p.load,p.pv,p.grid,p.battery,p.voltage].allSatisfy { $0.isFinite } && p.ts > 0 && p.ts <= Date().timeIntervalSince1970+60 }),
              zip(samples,samples.dropFirst()).allSatisfy({ $0.ts < $1.ts }) else { throw ProtocolError.invalid("Некорректная история сервера") }
        return self
    }
}

struct HistorySummary {
    var homeKWh:Double
    var meanHomeWatts:Double
    var observedSeconds:Double
    static func calculate(_ points:[HistoryPoint],maximumGap:Double)->HistorySummary? {
        var wh=0.0,seconds=0.0
        for (a,b) in zip(points,points.dropFirst()) {
            let dt=b.ts-a.ts
            guard dt>0,dt<=maximumGap,a.load.isFinite,b.load.isFinite else{continue}
            wh += (max(0,a.load)+max(0,b.load))*0.5*dt/3600;seconds += dt
        }
        guard seconds>0 else{return nil}
        return Self(homeKWh:wh/1000,meanHomeWatts:wh*3600/seconds,observedSeconds:seconds)
    }
}
