import SwiftUI
import WidgetKit

@MainActor final class EnergyModel: ObservableObject {
    @Published var snapshot = SharedStore.load()
    @Published var status = "Подключитесь к домашнему Wi‑Fi"
    @Published var widgetError: String?
    @Published var connected = false
    let collector = LocalCollector()
    private var widgetReload = Date.distantPast
    init() {
        collector.onStatus = { [weak self] text in self?.status = text }
        collector.onSnapshot = { [weak self] snapshot in
            guard let self else { return }
            self.snapshot = snapshot
            do { try SharedStore.save(snapshot); self.widgetError = nil }
            catch { self.widgetError = error.localizedDescription }
            if Date().timeIntervalSince(self.widgetReload) >= 30 {
                self.widgetReload = Date(); WidgetCenter.shared.reloadAllTimelines()
            }
        }
    }
    func connect(ip: String, pn: String) {
        snapshot = nil; connected = true; collector.start(ip: ip, pn: pn)
    }
    func stop() {
        collector.stop(); connected = false; status = "Подключение остановлено"
        WidgetCenter.shared.reloadAllTimelines()
    }
    func demo() {
        stop(); snapshot = .preview; status = "Демонстрация · не текущие показания"
        // Demonstration values never overwrite the widget's real snapshot.
    }
}
@main struct GlassEnergyApp: App {
    @StateObject private var model = EnergyModel()
    @Environment(\.scenePhase) private var phase
    var body: some Scene {
        WindowGroup { DashboardView().environmentObject(model).preferredColorScheme(.dark).tint(.energyOrange) }
            .onChange(of: phase) { _, phase in
                if phase == .background { model.stop() }
            }
    }
}
struct DashboardView: View {
    @EnvironmentObject var model: EnergyModel
    @State private var settings = false
    var body: some View {
        NavigationStack {
            TimelineView(.periodic(from: .now, by: 5)) { context in
                ScrollView {
                    VStack(spacing: 14) {
                        HStack {
                            VStack(alignment: .leading, spacing: 5) {
                                Text("Домашняя станция").font(.caption).foregroundStyle(.secondary)
                                Text("Обзор станции").font(.title.bold())
                            }
                            Spacer()
                            Button { settings = true } label: { Image(systemName: "slider.horizontal.3").padding(12).background(Color.energyCard, in: RoundedRectangle(cornerRadius: 12)) }
                            .accessibilityLabel("Настройки подключения")
                        }.padding(.vertical, 8)
                        Label(model.status, systemImage: "circle.fill").font(.caption).foregroundStyle(Color.energyOrange).frame(maxWidth: .infinity, alignment: .leading)
                        if let snapshot = model.snapshot {
                            if snapshot.demo { Text("ДЕМО · данные со скриншота").font(.caption.bold()).foregroundStyle(.orange) }
                            else if snapshot.stale(at: context.date) { Label("Последнее измерение · \(snapshot.timestamp.formatted(date: .omitted, time: .shortened))", systemImage: "clock").font(.caption).foregroundStyle(.secondary) }
                        } else {
                            EnergyCard {
                                VStack(alignment: .leading, spacing: 12) {
                                    Text("Подключение без сервера").font(.headline)
                                    Text("Закройте Glass Energy на ПК. Подключите iPhone к тому же Wi‑Fi, что и инвертор.").font(.subheadline).foregroundStyle(.secondary)
                                    Button("Настроить подключение") { settings = true }.buttonStyle(.borderedProminent).foregroundStyle(.black)
                                }
                            }
                        }
                        reserve
                        EnergyCard {
                            VStack(alignment: .leading, spacing: 8) {
                                Text("Потоки энергии").font(.title3.bold())
                                FlowDiagram(snapshot: model.snapshot)
                            }
                        }
                        LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible())], spacing: 12) {
                            metric("Выход", key: "output_voltage", unit: "В", decimals: 1)
                            metric("Частота", key: "output_frequency", unit: "Гц", decimals: 1)
                            metric("Нагрузка", key: "load_percent", unit: "%")
                            metric("Температура", key: "inverter_temperature", unit: "°C")
                        }
                        if let error = model.widgetError { Text(error).font(.caption).foregroundStyle(.secondary) }
                        Text("Без сервера виджет показывает последнее измерение из открытого приложения. После сворачивания соединение останавливается.").font(.caption).foregroundStyle(.secondary).padding(.vertical, 8)
                    }.padding(18).frame(maxWidth: 620).frame(maxWidth: .infinity)
                }.background(Color.energyBackground)
            }.toolbar(.hidden, for: .navigationBar)
             .sheet(isPresented: $settings) { ConnectionSettings().environmentObject(model) }
        }
    }
    private var reserve: some View {
        EnergyCard {
            VStack(alignment: .leading, spacing: 16) {
                HStack(alignment: .top) {
                    Text("Ваш резерв").font(.title3.bold())
                    Spacer()
                    VStack(alignment: .trailing, spacing: 3) {
                        Text(energyNumber(model.snapshot?.value("battery_voltage"), suffix: "В", decimals: 1)).font(.title3.bold())
                        Text("Напряжение").font(.caption).foregroundStyle(.secondary)
                    }
                }
                BatteryRing(percent: model.snapshot?.percent).frame(width: 174, height: 174).frame(maxWidth: .infinity)
                Text(model.snapshot?.status ?? "Ожидаем измерения").font(.subheadline.weight(.semibold)).foregroundStyle(Color.energyOrange).frame(maxWidth: .infinity)
                Divider().overlay(.white.opacity(0.04))
                EstimateText(label: model.snapshot?.runtimeScenario == false ? "До отключения" : "Если питать дом от батареи", minutes: model.snapshot?.runtimeMinutes)
                EstimateText(label: model.snapshot?.chargeScenario == false ? "До полного заряда" : "Если заряжать на 60 А", minutes: model.snapshot?.chargeMinutes)
                Text("Время ориентировочное · низкая точность\nПрогноз по напряжению и измеренной энергии, независимо от процента инвертора.").font(.caption2).foregroundStyle(.secondary)
            }
        }
    }
    private func metric(_ title: String, key: String, unit: String, decimals: Int = 0) -> some View {
        EnergyCard {
            VStack(alignment: .leading, spacing: 6) {
                Text(title).font(.caption).foregroundStyle(.secondary)
                Text(energyNumber(model.snapshot?.value(key), suffix: unit, decimals: decimals)).font(.title3.bold()).minimumScaleFactor(0.6).lineLimit(1)
            }
        }
    }
}
struct ConnectionSettings: View {
    @EnvironmentObject var model: EnergyModel
    @Environment(\.dismiss) private var dismiss
    @AppStorage("loggerIP") private var ip = "192.168.0.119"
    @AppStorage("loggerPN") private var pn = "E50000253990808091"
    var body: some View {
        NavigationStack {
            Form {
                Section("Домашний Wi‑Fi · без VPS") {
                    TextField("IP логгера", text: $ip).keyboardType(.decimalPad)
                    TextField("Номер модуля", text: $pn).textInputAutocapitalization(.never).autocorrectionDisabled()
                    Text("TCP-порт телефона: 8899. Интернет не требуется; iPhone и логгер должны видеть друг друга в одной сети.").font(.caption).foregroundStyle(.secondary)
                }
                Section {
                    Text("Подключение переключит логгер с ПК или VPS на iPhone. Сначала закройте прежнюю программу и разрешите доступ к локальной сети.").font(.subheadline)
                    Button("Подключить к iPhone") { model.connect(ip: ip.trimmingCharacters(in: .whitespaces), pn: pn.trimmingCharacters(in: .whitespaces)); dismiss() }
                    Button("Остановить соединение") { model.stop(); dismiss() }
                }
                Section("Виджет") {
                    Text("Добавьте «Glass Energy» на экран Домой. Маленький виджет показывает резерв, большой — резерв и потоки. Чтобы обновить показания без сервера, откройте приложение и подключитесь.")
                    Text("Для передачи данных виджету оба компонента должны быть подписаны с одной App Group. Если AltStore изменит её идентификатор, потребуется согласовать настройки подписи проекта.").font(.caption).foregroundStyle(.secondary)
                }
                Section { Button("Посмотреть демонстрацию") { model.demo(); dismiss() } }
            }.navigationTitle("Подключение").navigationBarTitleDisplayMode(.inline)
             .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Готово") { dismiss() } } }
        }.preferredColorScheme(.dark)
    }
}
