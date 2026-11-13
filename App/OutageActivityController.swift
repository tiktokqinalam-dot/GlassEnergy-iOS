import ActivityKit
import CryptoKit
import SwiftUI
import UIKit

@MainActor final class OutageActivityController: ObservableObject {
    @Published private(set) var enabled: Bool
    @Published private(set) var status = "Отключение обнаруживается при открытом приложении"
    private struct Record: Codable { var monitor = GridEventMonitor(); var lastStartedID: String? }
    private var record = Record()
    private var sourceKey = ""
    private var work: Task<Void, Never>?
    private let defaults = UserDefaults.standard
    init() { enabled = UserDefaults.standard.object(forKey: "outageLiveActivityEnabled") as? Bool ?? true }
    private var key: String { "outageLiveActivityRecord." + sourceKey }
    func useStation(_ identifier: String) {
        let next = SHA256.hash(data: Data(identifier.utf8)).map { String(format: "%02x", $0) }.joined()
        guard next != sourceKey else { return }
        sourceKey = next
        record = defaults.data(forKey: key).flatMap { try? JSONDecoder().decode(Record.self, from: $0) } ?? Record()
        enqueue { [weak self] in
            guard let self else { return }
            for activity in Activity<OutageActivityAttributes>.activities where activity.attributes.sourceKey != self.sourceKey {
                await activity.end(nil, dismissalPolicy: .immediate)
            }
        }
    }
    func setEnabled(_ value: Bool) {
        enabled = value; defaults.set(value, forKey: "outageLiveActivityEnabled")
        if !value {
            status = "Live Activity выключена"
            enqueue {
                for activity in Activity<OutageActivityAttributes>.activities {
                    await activity.end(nil, dismissalPolicy: .immediate)
                }
            }
        } else { status = "Ждём подтверждённое отключение сети" }
    }
    private func save() { if let data = try? JSONEncoder().encode(record) { defaults.set(data, forKey: key) } }
    private func enqueue(_ action: @escaping @MainActor () async -> Void) {
        let previous = work
        work = Task { await previous?.value; await action() }
    }
    func receive(_ sample: EnergySnapshot) {
        guard enabled, !sourceKey.isEmpty, !sample.demo else { return }
        let event = record.monitor.consume(sample)
        save()
        let source = sourceKey
        enqueue { [weak self] in
            guard let self, self.enabled, self.sourceKey == source else { return }
            await self.reconcile(sample, event: event)
        }
    }
    private func content(_ sample: EnergySnapshot, phase: String) -> ActivityContent<OutageActivityAttributes.ContentState> {
        let state = OutageActivityAttributes.ContentState(phase: phase,
            measurementTimestamp: sample.timestamp.timeIntervalSince1970,
            observedSince: (record.monitor.observedSince ?? sample.timestamp).timeIntervalSince1970,
            percent: sample.percent, loadWatts: sample.value("output_power"),
            runtimeMinutes: sample.displayedRuntimeMinutes)
        let valid = !sample.stale() && GridEventMonitor.presence(sample) != .unknown
        return ActivityContent(state: state, staleDate: valid ? sample.timestamp.addingTimeInterval(30) : .now)
    }
    private func reconcile(_ sample: EnergySnapshot, event: GridEvent?) async {
        let activities = Activity<OutageActivityAttributes>.activities.filter { $0.attributes.sourceKey == sourceKey }
        if record.monitor.confirmed == .available || record.monitor.suppressedUntilNextOutage {
            let phase = event?.kind == .charging || record.monitor.suppressedUntilNextOutage ? "charging" : "restored"
            for activity in activities { await activity.end(content(sample, phase: phase), dismissalPolicy: .immediate) }
            status = phase == "charging" ? "Зарядка началась · карточка закрыта" : "Сеть доступна · карточка скрыта"
            return
        }
        guard record.monitor.confirmed == .unavailable,
              let id = record.monitor.outageID else { return }
        let current = activities.first { $0.attributes.eventID == id && ($0.activityState == .active || $0.activityState == .stale) }
        if let current {
            await current.update(content(sample, phase: "outage"))
            status = sample.stale() ? "Карточка показывает последнее измерение" : "Карточка обновляется при открытом приложении"
            return
        }
        // Persisted event identity prevents a dismissed/ended card from being
        // recreated every 5 seconds or on the next app launch.
        guard record.lastStartedID != id, !sample.stale(), UIApplication.shared.applicationState == .active else { return }
        guard ActivityAuthorizationInfo().areActivitiesEnabled else { status = "Разрешите Live Activities в настройках iOS для Glass Energy"; return }
        do {
            for activity in activities { await activity.end(nil, dismissalPolicy: .immediate) }
            let attributes = OutageActivityAttributes(stationName: "Домашняя станция", sourceKey: sourceKey, eventID: id)
            _ = try Activity.request(attributes: attributes, content: content(sample, phase: "outage"), pushType: nil)
            record.lastStartedID = id; save(); status = "Карточка отключения открыта"
        } catch { status = "iOS не разрешила открыть Live Activity. Проверьте разрешение в настройках приложения." }
    }
}

struct OutageSettingsCard: View {
    @ObservedObject var controller: OutageActivityController
    var body: some View {
        EnergyCard {
            VStack(alignment: .leading, spacing: 12) {
                Toggle("Карточка отключения света", isOn: Binding(get: { controller.enabled }, set: controller.setEnabled))
                    .font(.system(size: 16, weight: .semibold)).tint(.energyOrange)
                Text("Появляется после подтверждённого отключения. Закрывается при возвращении сети или начале зарядки батареи. Без звуков и повторных уведомлений.")
                    .font(.subheadline).foregroundStyle(.secondary)
                Text("В этой сборке: обнаружение и обновление раз в 5 секунд, пока приложение открыто. При закрытом приложении автоматический запуск недоступен. На заблокированном экране карточка остаётся, но без свежих данных помечается как устаревшая.")
                    .font(.caption).foregroundStyle(.secondary)
                Text(controller.status).font(.caption).foregroundStyle(.secondary)
            }
        }
    }
}
