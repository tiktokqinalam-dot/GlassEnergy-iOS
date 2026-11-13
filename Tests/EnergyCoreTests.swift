import XCTest
@testable import EnergyCore

final class EnergyCoreTests: XCTestCase {
    func testKnownRequestAndCRC() {
        let request = Modbus.request(start: 201, count: 34)
        XCTAssertEqual(Array(request.prefix(6)), [1,3,0,201,0,34])
        XCTAssertEqual(Modbus.crc(Array(request)), 0)
        XCTAssertEqual(Modbus.crc([1,3,0,0,0,10]), 0xcdc5)
    }
    func testFrameSignedDecodeAndCorruption() throws {
        var bytes: [UInt8] = [1,3,2,0xfe,0x22]
        let crc = Modbus.crc(bytes); bytes += [UInt8(crc & 255),UInt8(crc >> 8)]
        let raw = try Modbus.decode(Data(bytes), start: 217, count: 1)
        let schema = Modbus.Schema(live: [.init(key: "battery_average_power", register: 217, divisor: nil, signed: true, word_count: nil)])
        XCTAssertEqual(Modbus.values(raw, schema: schema)["battery_average_power"], -478)
        bytes[3] ^= 1
        XCTAssertThrowsError(try Modbus.decode(Data(bytes), start: 217, count: 1))
    }
    func testWrongLengthAndModbusException() {
        XCTAssertThrowsError(try Modbus.decode(Data([1,3]), start: 201, count: 34))
        var bytes: [UInt8] = [1,0x83,2]
        let crc = Modbus.crc(bytes); bytes += [UInt8(crc & 255),UInt8(crc >> 8)]
        XCTAssertThrowsError(try Modbus.decode(Data(bytes), start: 201, count: 34))
    }
    func testStalenessDoesNotBecomeFreshOnWidgetReload() {
        let date = Date(timeIntervalSince1970: 1000)
        let sample = EnergySnapshot(timestamp: date, values: [:])
        XCTAssertFalse(sample.stale(at: date.addingTimeInterval(10)))
        XCTAssertTrue(sample.stale(at: date.addingTimeInterval(40)))
        XCTAssertTrue(sample.stale(at: date.addingTimeInterval(-100)))
    }
    func testEstimatorNeverUsesInverterPercent() {
        var a = EnergyEstimator(), b = EnergyEstimator()
        let date = Date(timeIntervalSince1970: 1000)
        var lowSOC = EnergySnapshot(timestamp: date, values: ["battery_voltage":26.1,"battery_average_power":-478,"output_power":362,"battery_percent":10])
        var highSOC = lowSOC;highSOC.values["battery_percent"] = 100
        XCTAssertEqual(a.apply(lowSOC).runtimeMinutes, b.apply(highSOC).runtimeMinutes)
        lowSOC.timestamp = date.addingTimeInterval(300)
        var fresh = EnergyEstimator()
        XCTAssertEqual(a.apply(lowSOC).runtimeMinutes, fresh.apply(lowSOC).runtimeMinutes)
    }
    func testMissingDataAndReadableTime() {
        var estimator = EnergyEstimator()
        XCTAssertNil(estimator.apply(EnergySnapshot(timestamp: .now, values: [:])).runtimeMinutes)
        XCTAssertEqual(durationWords(465), "7 часов 45 минут")
        XCTAssertEqual(durationWords(nil), "Недостаточно данных")
        XCTAssertEqual(energyNumber(nil, suffix: "Вт"), "—")
    }
    func testCloudConfigRejectsHTTPAndMissingPin() throws {
        let valid = CloudConfig(url: "https://217.24.170.234:42721/v1/snapshot", token: String(repeating: "a", count: 43), certificateSHA256: String(repeating: "b", count: 64))
        XCTAssertNoThrow(try valid.validated())
        var bad = valid; bad.url = "http://217.24.170.234:42721/v1/snapshot"
        XCTAssertThrowsError(try bad.validated())
        bad = valid; bad.certificateSHA256 = ""
        XCTAssertThrowsError(try bad.validated())
        let data = try JSONEncoder().encode(valid)
        let code = "GLASS1." + data.base64EncodedString().replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
        XCTAssertEqual(try CloudConfig.parse(code).token, valid.token)
        XCTAssertEqual(try CloudConfig.parse(" "+String(code.prefix(64))+"\n"+String(code.dropFirst(64))).token, valid.token)
    }
    func testCloudTimestampAndForecastUseServerMeasurement() throws {
        let body = Data(#"{"schema_version":1,"timestamp":1000,"connected":true,"fresh":true,"values":{"battery_voltage":28.2},"forecast":{"runtime_minutes":465,"charge_minutes":60,"runtime_scenario":true,"charge_scenario":true}}"#.utf8)
        let payload = try JSONDecoder().decode(CloudPayload.self, from: body)
        let sample = try XCTUnwrap(payload.snapshot(now: Date(timeIntervalSince1970: 1010)))
        XCTAssertEqual(sample.timestamp.timeIntervalSince1970, 1000)
        XCTAssertEqual(sample.runtimeMinutes, 465)
        XCTAssertTrue(sample.stale(at: Date(timeIntervalSince1970: 1100)))
        var offline = sample; offline.cloudConnected = false
        XCTAssertTrue(offline.stale(at: Date(timeIntervalSince1970: 1001)))
    }

    func testSavedProfilesUpdateWithoutDuplicatingAndKeepName() {
        var profiles: [CloudProfile] = []
        var config = CloudConfig(url: "https://example.com/v1/snapshot", token: String(repeating: "a", count: 43), certificateSHA256: String(repeating: "b", count: 64))
        CloudProfiles.remember(&profiles, config: config, name: "Дом", date: Date(timeIntervalSince1970: 100))
        let id = profiles[0].id
        config.token = String(repeating: "c", count: 43)
        CloudProfiles.remember(&profiles, config: config, name: nil, date: Date(timeIntervalSince1970: 200))
        XCTAssertEqual(profiles.count, 1)
        XCTAssertEqual(profiles[0].name, "Дом")
        XCTAssertEqual(profiles[0].config.token, config.token)
        XCTAssertEqual(profiles[0].id, id)
        config.url = "https://other.example.com/v1/snapshot"
        CloudProfiles.remember(&profiles, config: config, name: "Дача", date: Date(timeIntervalSince1970: 300))
        XCTAssertEqual(profiles.count, 2)
        XCTAssertEqual(profiles.first?.name, "Дача")
    }

    func testHistoryValidationAndGaps() throws {
        let source = """
        {"schema_version":1,"resolution_seconds":216,"samples":[{"ts":1000,"load":400,"pv":0,"grid":0,"battery":-500,"voltage":26.1,"soc":80},{"ts":5000,"load":400,"pv":0,"grid":0,"battery":-500,"voltage":25.9,"soc":99}]}
        """
        let history = try JSONDecoder().decode(ServerHistory.self,from:Data(source.utf8)).validated()
        XCTAssertEqual(history.samples.count,2)
        XCTAssertEqual(history.samples[1].ts-history.samples[0].ts,4000)
        var reversed = history; reversed.samples.reverse()
        XCTAssertThrowsError(try reversed.validated())
        var wrong = history; wrong.schema_version = 2
        XCTAssertThrowsError(try wrong.validated())
    }

    func testGridSupplySmallDrawIsNotBackupCountdown() {
        var s = EnergySnapshot(timestamp:Date(),values:["grid_power":462,"output_power":445,"battery_average_power":-39,"battery_voltage":28.2])
        s.runtimeMinutes = 5235; s.runtimeScenario = false
        XCTAssertTrue(s.gridSupportingHome)
        XCTAssertEqual(s.status,"Питание от сети")
        XCTAssertNil(s.displayedRuntimeMinutes)
        XCTAssertEqual(s.batteryPower,-39)
        s.values["battery_average_power"] = -500
        XCTAssertFalse(s.gridSupportingHome)
        XCTAssertEqual(s.status,"Питает ваш дом")
        XCTAssertEqual(s.displayedRuntimeMinutes,5235)
    }
    func testGridVoltageAloneDoesNotHideSBUDischarge() {
        var s = EnergySnapshot(timestamp:Date(),values:["grid_voltage":230,"operating_mode":3,"grid_power":0,"output_power":445,"battery_average_power":-500])
        XCTAssertFalse(s.gridSupportingHome)
        s.values["battery_average_power"] = -39
        XCTAssertFalse(s.gridSupportingHome)
        XCTAssertNil(s.displayedRuntimeMinutes)
        XCTAssertEqual(s.status,"Небольшой расход батареи")
    }
    func testBypassWithMissingGridWattReadingIsRecognized() {
        let s = EnergySnapshot(timestamp:Date(),values:["grid_voltage":230,"operating_mode":2,"output_power":445,"battery_average_power":-39])
        XCTAssertTrue(s.gridSupportingHome)
    }

    func testPowerBalancePreservesBatterySignAndRequiresMeasurements() {
        var s=EnergySnapshot(timestamp:Date(),values:["grid_power":462,"pv_power":0,"output_power":445,"battery_average_power":-39])
        XCTAssertEqual(s.powerBalance,56)
        s.values["battery_average_power"]=100
        XCTAssertEqual(s.powerBalance,-83)
        s.values.removeValue(forKey:"pv_power")
        XCTAssertNil(s.powerBalance)
    }
    func testHistorySummaryDoesNotIntegrateMissingIntervals() {
        let rows=[HistoryPoint(ts:1000,load:360,pv:0,grid:0,battery:-400,voltage:26,soc:nil),HistoryPoint(ts:1060,load:360,pv:0,grid:0,battery:-400,voltage:26,soc:nil),HistoryPoint(ts:10000,load:360,pv:0,grid:0,battery:-400,voltage:26,soc:nil)]
        let summary=HistorySummary.calculate(rows,maximumGap:75)
        XCTAssertEqual(summary?.observedSeconds,60)
        XCTAssertEqual(summary?.meanHomeWatts,360)
        XCTAssertEqual(summary?.homeKWh,0.006)
        XCTAssertNil(HistorySummary.calculate([rows[0],rows[2]],maximumGap:75))
    }

}

