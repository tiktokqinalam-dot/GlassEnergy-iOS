import ActivityKit
import SwiftUI
import WidgetKit

struct OutageLiveActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: OutageActivityAttributes.self) { context in
            OutageCardView(state: context.state, stale: context.isStale)
                .activityBackgroundTint(Color.energyCard)
                .activitySystemActionForegroundColor(.energyOrange)
                .widgetURL(URL(string: "glassenergy://overview"))
        } dynamicIsland: { context in
            DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    Label(context.isStale ? "Нет данных" : "Без сети", systemImage: context.isStale ? "clock" : "powerplug.fill")
                        .font(.subheadline).foregroundStyle(Color.energyOrange)
                }
                DynamicIslandExpandedRegion(.trailing) {
                    Text(energyNumber(context.state.percent, suffix: "%")).font(.title3.weight(.semibold)).monospacedDigit()
                }
                DynamicIslandExpandedRegion(.center) {
                    Text(energyNumber(context.state.loadWatts, suffix: "Вт")).font(.title2.weight(.semibold)).monospacedDigit()
                }
                DynamicIslandExpandedRegion(.bottom) {
                    HStack {
                        Text(context.isStale ? "Последнее измерение" : "Резерв")
                        Spacer()
                        if context.isStale { Text(Date(timeIntervalSince1970: context.state.measurementTimestamp), style: .time) }
                        else { Text(context.state.runtimeMinutes.map { "≈ " + durationWords($0) } ?? "Мало данных") }
                    }.font(.caption).foregroundStyle(.secondary)
                }
            } compactLeading: {
                Image(systemName: context.isStale ? "clock" : "bolt.fill").foregroundStyle(Color.energyOrange)
            } compactTrailing: {
                Text(energyNumber(context.state.percent, suffix: "%")).font(.caption2).monospacedDigit()
            } minimal: {
                Image(systemName: context.isStale ? "clock" : "bolt.fill").foregroundStyle(Color.energyOrange)
            }
            .keylineTint(.energyOrange)
            .widgetURL(URL(string: "glassenergy://overview"))
        }
    }
}
