#if os(iOS)
import ActivityKit
import Foundation

struct OutageActivityAttributes: ActivityAttributes {
    struct ContentState: Codable, Hashable {
        var phase: String
        var measurementTimestamp: Double
        var observedSince: Double
        var percent: Double?
        var loadWatts: Double?
        var runtimeMinutes: Double?
    }
    var stationName: String
    var sourceKey: String
    var eventID: String
}
#endif
