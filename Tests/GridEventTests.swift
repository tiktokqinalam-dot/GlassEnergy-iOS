import XCTest
@testable import EnergyCore

final class GridEventTests: XCTestCase {
    private func sample(_ seconds: Double, voltage: Double? = 230, battery: Double = -78, connected: Bool = true) -> EnergySnapshot {
        var values = ["grid_power": 0.0, "output_power": 307.0, "battery_average_power": battery]
        if let voltage { values["grid_voltage"] = voltage; values["grid_frequency"] = voltage > 80 ? 50 : 0 }
        return EnergySnapshot(timestamp: Date(timeIntervalSince1970: 1000 + seconds), values: values,
            runtimeMinutes: 120, chargeMinutes: nil, cloudConnected: connected)
    }
    private func feed(_ monitor: inout GridEventMonitor, _ sample: EnergySnapshot) -> GridEvent? {
        monitor.consume(sample, now: sample.timestamp)
    }
    func testZeroGridImportDuringSBUIsNotAnOutage() {
        var m = GridEventMonitor()
        for t in stride(from: 0.0, through: 30, by: 5) { XCTAssertNil(feed(&m, sample(t, battery: -1000))) }
        XCTAssertEqual(m.confirmed, .available)
    }
    func testConfirmedOutageIsOneEventAcrossRepeatedSamplesAndPersistence() throws {
        var m = GridEventMonitor()
        for t in [0.0, 5, 10] { XCTAssertNil(feed(&m, sample(t))) }
        XCTAssertNil(feed(&m, sample(15, voltage: 0)))
        XCTAssertNil(feed(&m, sample(20, voltage: 0)))
        let event = feed(&m, sample(25, voltage: 0))
        XCTAssertEqual(event?.kind, .outage)
        m = try JSONDecoder().decode(GridEventMonitor.self, from: JSONEncoder().encode(m))
        for t in [30.0, 35, 40] { XCTAssertNil(feed(&m, sample(t, voltage: 0))) }
        XCTAssertEqual(m.outageID, event?.id)
    }
    func testChargeClosesEventWithoutClaimingGridRestoredAndDoesNotReopen() {
        var m = GridEventMonitor()
        _ = feed(&m, sample(0, voltage: 0)); _ = feed(&m, sample(5, voltage: 0))
        let first = feed(&m, sample(10, voltage: 0))
        XCTAssertEqual(first?.kind, .outage)
        XCTAssertNil(feed(&m, sample(15, voltage: 0, battery: 200)))
        XCTAssertNil(feed(&m, sample(20, voltage: 0, battery: 200)))
        XCTAssertEqual(feed(&m, sample(25, voltage: 0, battery: 200))?.kind, .charging)
        XCTAssertEqual(m.confirmed, .unavailable)
        for t in [30.0, 35, 40] { XCTAssertNil(feed(&m, sample(t, voltage: 0))) }
        XCTAssertTrue(m.suppressedUntilNextOutage)
        for t in [45.0, 50] { XCTAssertNil(feed(&m, sample(t))) }
        XCTAssertEqual(feed(&m, sample(55))?.kind, .restored)
        for t in [60.0, 65] { XCTAssertNil(feed(&m, sample(t, voltage: 0))) }
        let next = feed(&m, sample(70, voltage: 0))
        XCTAssertEqual(next?.kind, .outage); XCTAssertNotEqual(next?.id, first?.id)
    }
    func testMissingVoltageStaleDataAndSingleDropNeverCreateOutage() {
        var m = GridEventMonitor()
        for t in [0.0, 5, 10] { XCTAssertNil(feed(&m, sample(t, voltage: nil))) }
        for t in [15.0, 20, 25] { XCTAssertNil(feed(&m, sample(t, voltage: 0, connected: false))) }
        XCTAssertNil(feed(&m, sample(30, voltage: 0)))
        for t in [35.0, 40, 45] { XCTAssertNil(feed(&m, sample(t))) }
        XCTAssertEqual(m.confirmed, .available)
    }
    func testRepeatedTimestampCannotConfirmAndGapsRestartConfirmation() {
        var m = GridEventMonitor()
        let first = sample(0, voltage: 0)
        for _ in 0..<10 { XCTAssertNil(feed(&m, first)) }
        XCTAssertEqual(m.confirmed, .unknown)
        XCTAssertNil(feed(&m, sample(25, voltage: 0)))
        XCTAssertNil(feed(&m, sample(30, voltage: 0)))
        XCTAssertEqual(feed(&m, sample(35, voltage: 0))?.kind, .outage)
    }
    func testDemoNeverProducesActivityEvent() {
        var m = GridEventMonitor()
        for t in [0.0, 5, 10] { var s = sample(t, voltage: 0); s.demo = true; XCTAssertNil(feed(&m, s)) }
        XCTAssertEqual(m.confirmed, .unknown)
    }
    func testSmallSeventyEightWattDrawDoesNotOverrideClearGridSupply() {
        var s = sample(0); s.values["grid_power"] = 318
        XCTAssertTrue(s.gridSupportingHome)
        s.values["battery_average_power"] = -500
        XCTAssertFalse(s.gridSupportingHome)
    }
}
