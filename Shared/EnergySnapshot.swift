import Foundation

struct EnergySnapshot: Codable {
    var timestamp: Date
    var values: [String: Double]
    var runtimeMinutes: Double?
    var chargeMinutes: Double?
    var runtimeScenario: Bool = true
    var chargeScenario: Bool = true
    var demo: Bool = false
    var cloudConnected: Bool? = nil
    var forecastMethod: String? = nil
    var matchingCycles: Int? = nil
    var observedHours: Double? = nil
    var chargeComplete: Bool? = nil
    func value(_ key: String) -> Double? { values[key].flatMap { $0.isFinite ? $0 : nil } }
    var percent: Double? { value("battery_percent").flatMap { (0...100).contains($0) ? $0 : nil } }
    var batteryPower: Double { value("battery_average_power") ?? 0 }
    // A small DC draw during grid supply is not the house's backup demand.
    // Do not erase this measurement or mistake grid availability for bypass:
    // substantial battery discharge still counts in SBU / hybrid operation.
    var gridSupportingHome: Bool {
        let load = max(0,value("output_power") ?? 0)
        let smallDraw = batteryPower >= -max(120,load*0.20)
        let gridImport = value("grid_power") ?? 0
        let bypass = value("operating_mode") == 2 && (value("grid_voltage") ?? 0) > 80
        return smallDraw && (gridImport > max(20,load*0.75) || bypass)
    }
    var lowPowerDischarge: Bool { batteryPower < -20 && abs(batteryPower) < 75 }
    var runtimeLabel: String { gridSupportingHome ? "Автономность при отключении сети" : runtimeScenario ? "Если питать дом от батареи" : "До отключения" }
    var displayedRuntimeMinutes: Double? { gridSupportingHome || lowPowerDischarge ? nil : runtimeMinutes }
    var status: String {
        if gridSupportingHome { return batteryPower > 20 ? "От сети · батарея заряжается" : "Питание от сети" }
        if lowPowerDischarge { return "Небольшой расход батареи" }
        return batteryPower < -20 ? "Питает ваш дом" : batteryPower > 20 ? "Батарея заряжается" : "Батарея в ожидании"
    }
    var powerBalance: Double? {
        guard let grid=value("grid_power"),let pv=value("pv_power"),let load=value("output_power"),let battery=value("battery_average_power") else{return nil}
        return grid+pv-load-battery
    }
    var reserveHeadline: String { gridSupportingHome ? "От сети" : displayedRuntimeMinutes.map { "≈ " + durationWords($0) } ?? "—" }
    var chargeHeadline: String { chargeComplete == true ? "Заряжена" : chargeScenario ? "Ожидание" : chargeMinutes.map { "≈ " + durationWords($0) } ?? "—" }
    static var designPreview:Self {
        Self(timestamp:Date(),values:["operating_mode":3,"battery_percent":78,"battery_voltage":26.1,"battery_average_power":-584,"battery_average_current":-22.4,"output_power":472,"grid_power":0,"grid_voltage":0,"pv_power":0,"output_voltage":230,"output_frequency":50,"load_percent":11,"inverter_temperature":28],runtimeMinutes:225,chargeMinutes:120,runtimeScenario:false,chargeScenario:true,demo:true)
    }
    func stale(at date: Date = Date()) -> Bool { demo || cloudConnected == false || date.timeIntervalSince(timestamp) > 30 || timestamp.timeIntervalSince(date) > 60 }
    static var preview: Self {
        Self(timestamp: Date(), values: ["battery_percent": 100, "battery_voltage": 28.2,
            "battery_average_power": 0, "output_power": 399, "grid_power": 446,
            "pv_power": 0, "output_voltage": 230, "output_frequency": 50,
            "load_percent": 9, "inverter_temperature": 28], runtimeMinutes: 465,
             chargeMinutes: 60, demo: true)
    }
}

func energyNumber(_ value: Double?, suffix: String, decimals: Int = 0) -> String {
    guard let value, value.isFinite else { return "—" }
    return String(format: "%.*f", decimals, value).replacingOccurrences(of: ".", with: ",") + " " + suffix
}
func durationWords(_ minutes: Double?) -> String {
    guard let minutes, minutes.isFinite, minutes >= 0 else { return "Недостаточно данных" }
    let rounded = max(0, Int((minutes / 15).rounded()) * 15)
    if rounded == 0 { return "Меньше 15 минут" }
    let h = rounded / 60, m = rounded % 60
    if h == 0 { return "\(m) минут" }
    let ending = h % 10 == 1 && h % 100 != 11 ? "час" : (2...4).contains(h % 10) && !(12...14).contains(h % 100) ? "часа" : "часов"
    return "\(h) \(ending)" + (m == 0 ? "" : " \(m) минут")
}

// Deliberately broad LFP voltage seed, never derived from reported inverter SOC.
// Foreground-only integration. Gaps over 75 seconds restart the uncertain seed.
struct EnergyEstimator {
    private var last: EnergySnapshot?
    private var low = 0.0, high = 0.0
    private let capacity = 25.6 * 150.0
    private func fraction(_ voltage: Double) -> Double {
        let points: [(Double, Double)] = [(2.9,0),(3.1,0.03),(3.2,0.10),(3.25,0.22),(3.275,0.38),(3.29,0.52),(3.3,0.64),(3.325,0.80),(3.35,0.90),(3.4,0.97),(3.45,1)]
        if voltage <= points[0].0 { return 0 }
        for i in 1..<points.count where voltage <= points[i].0 {
            let a = points[i-1], b = points[i]
            return a.1 + (voltage-a.0)/(b.0-a.0)*(b.1-a.1)
        }
        return 1
    }
    mutating func apply(_ source: EnergySnapshot) -> EnergySnapshot {
        var snapshot = source
        guard let voltage = source.value("battery_voltage"), (18...35).contains(voltage),
              let power = source.value("battery_average_power"), let load = source.value("output_power") else { return snapshot }
        let elapsed = last.map { source.timestamp.timeIntervalSince($0.timestamp) } ?? 0
        if last == nil || elapsed <= 0 || elapsed > 75 {
            let current = abs(power) / max(voltage, 1)
            let loV = power < -20 ? voltage + current*0.002-0.04 : power > 20 ? voltage-current*0.025-0.10 : voltage-0.12
            let hiV = power < -20 ? voltage + current*0.020+0.04 : power > 20 ? voltage-current*0.003+0.04 : voltage+0.12
            low = capacity * max(0, fraction(loV/8)-0.15) * 0.80
            high = capacity * min(1, fraction(hiV/8)+0.15)
        } else if let previous = last {
            let wh = (previous.batteryPower + power) / 2 * elapsed / 3600
            low = min(capacity, max(0, low + wh * (wh > 0 ? 0.85 : 1.10)))
            high = min(capacity, max(low, high + wh * (wh > 0 ? 0.98 : 0.95)))
        }
        if voltage <= 23.4 && power < -20 { low = 0; high = min(high, capacity*0.05) }
        let actualDischarge = power < -20 && !source.gridSupportingHome && !source.lowPowerDischarge
        let demand = actualDischarge ? abs(power) : max(30, load / 0.88 + 35)
        snapshot.runtimeMinutes = ((low + high)/2) / demand * 60
        let chargeWatts = power > 20 ? power : voltage*60*0.90
        snapshot.chargeMinutes = max(0, capacity - (low+high)/2) / chargeWatts * 60
        snapshot.runtimeScenario = !actualDischarge
        snapshot.chargeScenario = power <= 20
        last = source
        return snapshot
    }
}

