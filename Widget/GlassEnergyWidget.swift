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
            completion(Timeline(entries: entries, policy: .after(now.addingTimeInterval(300))))
        }
    }

}
struct EnergyWidgetView: View {
    let entry:EnergyEntry
    @Environment(\.widgetFamily) private var family
    var body:some View {
        Group {
            if family == .accessoryInline {
                Text("Glass · \(energyNumber(entry.snapshot?.percent,suffix:"%")) · \(energyNumber(entry.snapshot?.value("output_power"),suffix:"Вт"))")
            } else if family == .accessoryCircular {
                Gauge(value:entry.snapshot?.percent ?? 0,in:0...100){Image(systemName:"bolt.fill")}currentValueLabel:{Text(energyNumber(entry.snapshot?.percent,suffix:"%"))}.gaugeStyle(.accessoryCircular)
            } else if family == .accessoryRectangular {
                VStack(alignment:.leading,spacing:3){
                    Text("Glass · \(energyNumber(entry.snapshot?.percent,suffix:"%"))").font(.headline)
                    Text("Дом \(energyNumber(entry.snapshot?.value("output_power"),suffix:"Вт"))").font(.caption)
                    if let date=entry.snapshot?.timestamp {Text("Снимок \(date.formatted(date:.omitted,time:.shortened))").font(.caption2)}
                }
            } else {
                EnergyWidgetContent(snapshot:entry.snapshot,size:family == .systemSmall ? .small : family == .systemLarge ? .large : .medium,date:entry.date,fetchFailed:entry.fetchFailed)
            }
        }.containerBackground(Color.energyBackground,for:.widget).widgetURL(URL(string:"glassenergy://overview"))
    }
}
struct GlassEnergyWidget: Widget {
    let kind = "GlassEnergyWidget"
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: kind, provider: EnergyProvider()) { entry in EnergyWidgetView(entry: entry) }
            .configurationDisplayName("Glass Energy")
            .description("Заряд, напряжение, прогноз и потоки энергии. С сервером обновляется самостоятельно; без него — последний снимок.")
            .supportedFamilies([.systemSmall, .systemMedium, .systemLarge, .accessoryRectangular,.accessoryCircular,.accessoryInline])
    }
}

@main struct GlassEnergyWidgets: WidgetBundle {
    var body: some Widget { GlassEnergyWidget(); OutageLiveActivity() }
}
