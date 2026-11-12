import SwiftUI
import WidgetKit

struct EnergyEntry: TimelineEntry {
    let date: Date
    let snapshot: EnergySnapshot?
    var fetchFailed: Bool = false
}
struct EnergyProvider: TimelineProvider {
    func placeholder(in context: Context) -> EnergyEntry { EnergyEntry(date: .now, snapshot: .preview) }
    func getSnapshot(in context: Context, completion: @escaping (EnergyEntry) -> Void) {
        completion(EnergyEntry(date: .now, snapshot: context.isPreview ? .preview : SharedStore.load()))
    }
    func getTimeline(in context: Context, completion: @escaping (Timeline<EnergyEntry>) -> Void) {
        Task {
            var snapshot = SharedStore.load(), failed = false
            if let config = SharedStore.loadCloudConfig(), config.enabled {
                do {
                    snapshot = try await CloudClient.fetch(config)
                    if let snapshot { try? SharedStore.save(snapshot) }
                } catch { failed = true }
            }
            let now = Date()
            var entries = [EnergyEntry(date: now, snapshot: snapshot, fetchFailed: failed)]
            if let snapshot, snapshot.timestamp.addingTimeInterval(31) > now {
                entries.append(EnergyEntry(date: snapshot.timestamp.addingTimeInterval(31), snapshot: snapshot, fetchFailed: failed))
            }
            completion(Timeline(entries: entries, policy: .after(now.addingTimeInterval(900))))
        }
    }

}
struct EnergyWidgetView: View {
    let entry: EnergyEntry
    @Environment(\.widgetFamily) private var family
    var body: some View {
        Group {
            if let snapshot = entry.snapshot {
                if family == .accessoryRectangular {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Glass · \(energyNumber(snapshot.percent, suffix: "%"))").font(.headline)
                        Text("\(energyNumber(snapshot.value("battery_voltage"), suffix: "В", decimals: 1)) · \(snapshot.timestamp.formatted(date: .omitted, time: .shortened))").font(.caption)
                        Text(snapshot.stale(at: entry.date) ? "Последнее измерение" : snapshot.status).font(.caption2)
                    }
                } else if family == .systemSmall {
                    VStack(alignment: .leading, spacing: 7) {
                        HStack { Image(systemName: "bolt.fill").foregroundStyle(Color.energyOrange); Text("Резерв").font(.caption.bold()); Spacer() }
                        HStack {
                            BatteryRing(percent: snapshot.percent, compact: true).frame(width: 77, height: 77)
                            Spacer(minLength: 2)
                            Text(energyNumber(snapshot.value("battery_voltage"), suffix: "В", decimals: 1)).font(.caption.bold()).minimumScaleFactor(0.7)
                        }
                        updated(snapshot)
                    }
                } else {
                    VStack(alignment: .leading, spacing: family == .systemLarge ? 10 : 6) {
                        HStack {
                            Text("Glass Energy").font(.headline)
                            Spacer()
                            Text(energyNumber(snapshot.value("battery_voltage"), suffix: "В", decimals: 1)).font(.subheadline.bold())
                        }
                        HStack(spacing: 15) {
                            BatteryRing(percent: snapshot.percent, compact: true).frame(width: family == .systemLarge ? 106 : 70, height: family == .systemLarge ? 106 : 70)
                            VStack(alignment: .leading, spacing: 5) {
                                Text(snapshot.status).font(.caption.weight(.semibold)).foregroundStyle(Color.energyOrange)
                                Text(durationWords(snapshot.runtimeMinutes)).font(.headline).minimumScaleFactor(0.7).lineLimit(1)
                                Text(snapshot.runtimeScenario ? "Если питать дом от батареи" : "До отключения").font(.caption2).foregroundStyle(.secondary)
                                if family == .systemLarge {
                                    Text("\(snapshot.chargeScenario ? "Если заряжать на 60 А" : "До полного заряда"): \(durationWords(snapshot.chargeMinutes))").font(.caption).minimumScaleFactor(0.7)
                                }
                            }
                        }
                        if family == .systemLarge {
                            Divider()
                            HStack(spacing: 6) {
                                watts("Солнце", "sun.max", snapshot.value("pv_power"))
                                watts("Сеть", "powerplug", snapshot.value("grid_power"))
                                watts("Дом", "house", snapshot.value("output_power"))
                                watts(snapshot.batteryPower > 20 ? "В батарею" : "Из батареи", "battery.75percent", snapshot.value("battery_average_power"))
                            }.padding(.vertical, 4)
                            Text("Время ориентировочное · низкая точность").font(.caption2).foregroundStyle(.secondary)
                        }
                        updated(snapshot)
                    }
                }
            } else {
                VStack(alignment: .leading, spacing: 8) {
                    Label("Glass Energy", systemImage: "bolt.fill").font(.headline).foregroundStyle(Color.energyOrange)
                    Text("Откройте приложение и подключитесь к инвертору").font(.subheadline)
                    Text("Нет сохранённых измерений").font(.caption).foregroundStyle(.secondary)
                }
            }
        }.containerBackground(Color.energyBackground, for: .widget).widgetURL(URL(string: "glassenergy://overview"))
    }
    private func watts(_ label: String, _ symbol: String, _ value: Double?) -> some View {
        VStack(spacing: 6) {
            Image(systemName: symbol).foregroundStyle(Color.energyOrange)
            Text(energyNumber(value.map(abs), suffix: "Вт")).font(.caption.bold()).minimumScaleFactor(0.6).lineLimit(1)
            Text(label).font(.system(size: 10)).foregroundStyle(.secondary).lineLimit(1).minimumScaleFactor(0.7)
        }.frame(maxWidth: .infinity)
    }
    private func updated(_ snapshot: EnergySnapshot) -> some View {
        HStack(spacing: 4) {
            Image(systemName: snapshot.stale(at: entry.date) ? "clock" : "checkmark.circle")
            Text(snapshot.demo ? "Демонстрация" : entry.fetchFailed ? "Нет связи · снимок" : snapshot.stale(at: entry.date) ? "Снимок" : "Измерено")
            Text(snapshot.timestamp, style: .time)
        }.font(.system(size: 10)).foregroundStyle(.secondary).lineLimit(1)
    }
}
@main struct GlassEnergyWidget: Widget {
    let kind = "GlassEnergyWidget"
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: kind, provider: EnergyProvider()) { entry in EnergyWidgetView(entry: entry) }
            .configurationDisplayName("Glass Energy")
            .description("Заряд, напряжение, прогноз и потоки энергии. С сервером обновляется самостоятельно; без него — последний снимок.")
            .supportedFamilies([.systemSmall, .systemMedium, .systemLarge, .accessoryRectangular])
    }
}
