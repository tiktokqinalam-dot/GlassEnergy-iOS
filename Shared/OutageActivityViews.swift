import SwiftUI

struct OutageCardView: View {
    let state: OutageActivityAttributes.ContentState
    var stale = false
    private var title: String { stale ? "Нет свежих данных" : state.phase == "charging" ? "Батарея заряжается" : state.phase == "restored" ? "Сеть восстановлена" : "Сеть недоступна" }
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 8) {
                Image(systemName: stale ? "clock.badge.exclamationmark" : "powerplug.fill").foregroundStyle(Color.energyOrange)
                Text(title).font(.system(size: 16, weight: .semibold))
                Spacer(minLength: 6)
                Text(energyNumber(state.percent, suffix: "%")).font(.system(size: 22, weight: .semibold, design: .rounded)).monospacedDigit()
            }
            HStack(alignment: .firstTextBaseline) {
                VStack(alignment: .leading, spacing: 3) {
                    Text("Дом").font(.caption).foregroundStyle(.secondary)
                    Text(energyNumber(state.loadWatts, suffix: "Вт")).font(.system(size: 23, weight: .semibold, design: .rounded)).monospacedDigit()
                }
                Spacer()
                VStack(alignment: .trailing, spacing: 3) {
                    Text(stale ? "Последний снимок" : "Оценка резерва").font(.caption).foregroundStyle(.secondary)
                    if stale { Text(Date(timeIntervalSince1970: state.measurementTimestamp), style: .time).font(.subheadline).monospacedDigit() }
                    else { Text(state.runtimeMinutes.map { "≈ " + durationWords($0) } ?? "Недостаточно данных").font(.system(size: 16, weight: .semibold, design: .rounded)).lineLimit(1).minimumScaleFactor(0.7) }
                }
            }
            if !stale {
                HStack(spacing: 4) {
                    Text("Наблюдаем без сети с")
                    Text(Date(timeIntervalSince1970: state.observedSince), style: .time)
                }.font(.caption2).foregroundStyle(.secondary)
            }
        }.padding(16)
    }
}
