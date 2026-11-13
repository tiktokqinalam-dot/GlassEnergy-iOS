import Foundation

enum GridPresence: String, Codable { case unknown, available, unavailable }
struct GridEvent: Equatable {
    enum Kind: String { case outage, restored, charging }
    var kind: Kind
    var id: String
    var observedSince: Date
}

// Grid POWER is not an outage signal: in SBU / solar mode it can be zero
// while mains is present. Require measured input voltage and fresh samples.
struct GridEventMonitor: Codable {
    private(set) var confirmed: GridPresence = .unknown
    private(set) var outageID: String?
    private(set) var observedSince: Date?
    private(set) var suppressedUntilNextOutage = false
    private var candidate: GridPresence = .unknown
    private var candidateSince: Date?
    private var candidateCount = 0
    private var chargeSince: Date?
    private var chargeCount = 0
    private var lastTimestamp: Date?

    static func presence(_ sample: EnergySnapshot) -> GridPresence {
        guard let voltage = sample.value("grid_voltage"), (0...310).contains(voltage) else { return .unknown }
        if voltage >= 150 { return .available }
        if voltage <= 80 {
            if let frequency = sample.value("grid_frequency"), frequency > 5 { return .unknown }
            return .unavailable
        }
        return .unknown
    }
    private mutating func clearCandidates() {
        candidate = .unknown; candidateSince = nil; candidateCount = 0
        chargeSince = nil; chargeCount = 0
    }
    mutating func consume(_ sample: EnergySnapshot, now: Date = Date()) -> GridEvent? {
        guard !sample.demo, !sample.stale(at: now) else { clearCandidates(); return nil }
        if let lastTimestamp, sample.timestamp <= lastTimestamp { return nil }
        if let lastTimestamp, sample.timestamp.timeIntervalSince(lastTimestamp) > 20 { clearCandidates() }
        lastTimestamp = sample.timestamp
        let state = Self.presence(sample)
        if sample.batteryPower > 20 {
            if chargeSince == nil { chargeSince = sample.timestamp; chargeCount = 0 }
            chargeCount += 1
        } else { chargeSince = nil; chargeCount = 0 }
        var event: GridEvent?
        if state == .unknown { candidate = .unknown; candidateSince = nil; candidateCount = 0 }
        else {
            if candidate != state { candidate = state; candidateSince = sample.timestamp; candidateCount = 0 }
            candidateCount += 1
            if let since = candidateSince, candidateCount >= 3,
               sample.timestamp.timeIntervalSince(since) >= 10, confirmed != state {
                confirmed = state
                if state == .unavailable {
                    let id = UUID().uuidString; outageID = id; observedSince = since
                    suppressedUntilNextOutage = false
                    event = GridEvent(kind: .outage, id: id, observedSince: since)
                } else {
                    if let id = outageID, let observedSince {
                        event = GridEvent(kind: .restored, id: id, observedSince: observedSince)
                    }
                    outageID = nil; observedSince = nil; suppressedUntilNextOutage = false
                }
            }
        }
        if confirmed == .unavailable, !suppressedUntilNextOutage,
           let chargeSince, chargeCount >= 3, sample.timestamp.timeIntervalSince(chargeSince) >= 10,
           let id = outageID, let observedSince {
            suppressedUntilNextOutage = true
            event = GridEvent(kind: .charging, id: id, observedSince: observedSince)
        }
        return event
    }
}
