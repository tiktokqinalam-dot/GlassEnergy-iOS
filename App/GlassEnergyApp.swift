import SwiftUI
import WidgetKit
import Charts

@MainActor final class EnergyModel: ObservableObject {
    @Published var snapshot = SharedStore.load()
    @Published var status = "Подключите сервер или домашний Wi‑Fi"
    @Published var widgetError: String?
    @Published var connected = false
    @Published var history: ServerHistory?
    @Published var historyStatus = "История загружается с VPS"
    @Published var marking = false
    let collector = LocalCollector()
    private var widgetReload = Date.distantPast
    private var cloudTask: Task<Void, Never>?
    private var generation = UUID()
    init() {
        collector.onStatus = { [weak self] text in self?.status = text }
        collector.onSnapshot = { [weak self] snapshot in self?.receive(snapshot) }
    }
    private func receive(_ sample: EnergySnapshot) {
        snapshot = sample
        do {
            try SharedStore.save(sample)
            widgetError = SharedStore.directory == nil ? "Общее хранилище недоступно: приложение работает, но настройки виджету не переданы. Проверьте App Groups при подписи." : nil
        } catch { widgetError = error.localizedDescription }
        if Date().timeIntervalSince(widgetReload) >= 30 {
            widgetReload = Date(); WidgetCenter.shared.reloadAllTimelines()
        }
    }
    func connect(ip: String, pn: String) {
        stop(); SharedStore.disableCloud()
        snapshot = nil; connected = true; collector.start(ip: ip, pn: pn)
    }
    func connectCloud(code: String, name: String) -> Bool {
        do {
            let config = try CloudConfig.parse(code)
            try SharedStore.saveCloudConfig(config, name: name)
            startCloud(config); WidgetCenter.shared.reloadAllTimelines()
            return true
        } catch { status = error.localizedDescription; return false }
    }
    func selectCloudProfile(_ profile: CloudProfile) -> Bool {
        do {
            var config = profile.config; config.enabled = true
            try SharedStore.saveCloudConfig(config, name: profile.name)
            startCloud(config); WidgetCenter.shared.reloadAllTimelines(); return true
        } catch { status = error.localizedDescription; return false }
    }
    func deleteCloudProfile(_ profile: CloudProfile) {
        if SharedStore.loadCloudConfig()?.url == profile.config.url { stop() }
        do { try SharedStore.deleteCloudProfile(profile); WidgetCenter.shared.reloadAllTimelines() }
        catch { status = error.localizedDescription }
    }
    private func startCloud(_ config: CloudConfig) {
        stop(); connected = true; status = "Подключаемся к серверу…"
        history = nil
        let run = UUID(); generation = run
        cloudTask = Task { [weak self] in
            var historyDue = Date.distantPast
            while !Task.isCancelled {
                do {
                    let fresh = try await CloudClient.fetch(config)
                    guard let self, self.generation == run, !Task.isCancelled else { return }
                    if let fresh {
                        self.receive(fresh)
                        self.status = fresh.stale() ? "Сервер на связи · ждём свежие данные логгера" : "На связи · сервер"
                    } else { self.status = "Сервер на связи · ожидаем логгер"; self.snapshot = nil }
                } catch {
                    guard let self, self.generation == run, !Task.isCancelled else { return }
                    self.status = "Сервер недоступен · показано последнее измерение"
                }
                if Date() >= historyDue {
                    do {
                        let data = try await CloudClient.history(config)
                        guard let self, self.generation == run, !Task.isCancelled else { return }
                        self.history = data; self.historyStatus = "История хранится на VPS, даже когда приложение закрыто"
                    } catch {
                        guard let self, self.generation == run, !Task.isCancelled else { return }
                        self.historyStatus = "История недоступна: проверьте сеть и обновите сборщик до 0.2"
                    }
                    historyDue = Date().addingTimeInterval(300)
                }
                do { try await Task.sleep(nanoseconds: 5_000_000_000) } catch { return }
            }
        }
    }
    func mark(_ kind: String) {
        guard let config = SharedStore.loadCloudConfig(), config.enabled else { historyStatus = "Подключите VPS"; return }
        marking = true
        Task {
            defer { marking = false }
            do { try await CloudClient.mark(config,kind:kind); historyStatus = "Отметка сохранена на VPS. Прогноз обновится со следующим измерением." }
            catch { historyStatus = error.localizedDescription }
        }
    }
    func resume() {
        if let config = SharedStore.loadCloudConfig(), config.enabled { startCloud(config) }
    }
    func stop() {
        generation = UUID(); cloudTask?.cancel(); cloudTask = nil
        collector.stop(); connected = false; status = "Обновление экрана остановлено"
        WidgetCenter.shared.reloadAllTimelines()
    }
    func demo() {
        stop(); snapshot = .preview; status = "Демонстрация · не текущие показания"
    }
}
@main struct GlassEnergyApp: App {
    @StateObject private var model = EnergyModel()
    @Environment(\.scenePhase) private var phase
    var body: some Scene {
        WindowGroup { DashboardView().environmentObject(model).preferredColorScheme(.dark).tint(.energyOrange) }
            .onChange(of: phase, initial: true) { _, phase in
                if phase == .background { model.stop() }
                if phase == .active { model.resume() }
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
                                    Text("Данные дома и вне дома").font(.headline)
                                    Text("Добавьте код из установщика VPS для работы через интернет или выберите прямой домашний Wi‑Fi.").font(.subheadline).foregroundStyle(.secondary)
                                    Button("Настроить подключение") { settings = true }.buttonStyle(.borderedProminent).foregroundStyle(.black)
                                }
                            }
                        }
                        NavigationLink { BatteryHistoryView().environmentObject(model) } label: {
                            Label("История батареи и прогноз", systemImage:"chart.xyaxis.line").frame(maxWidth:.infinity,alignment:.leading).padding(14).background(Color.energyCard,in:RoundedRectangle(cornerRadius:12))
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
                        Text("В режиме сервера виджет запрашивает показания самостоятельно. Частотой обновления управляет iOS. В прямом Wi‑Fi-режиме доступен последний снимок из приложения.").font(.caption).foregroundStyle(.secondary).padding(.vertical, 8)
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
                if let sample = model.snapshot, sample.gridSupportingHome {
                    VStack(alignment:.leading,spacing:3) {
                        Text("Работа от сети").font(.caption).foregroundStyle(.secondary)
                        Text("Обратный отсчёт не идёт").font(.system(size:20,weight:.semibold))
                        Text("Небольшой расход батареи не равен нагрузке дома при отключении сети.").font(.caption2).foregroundStyle(.secondary)
                    }
                } else { EstimateText(label: model.snapshot?.runtimeLabel ?? "Если питать дом от батареи", minutes: model.snapshot?.displayedRuntimeMinutes) }
                if model.snapshot?.chargeComplete == true { Text("Батарея заряжена").font(.headline) } else { EstimateText(label: model.snapshot?.chargeScenario == false ? "До полного заряда" : "Если заряжать на 60 А", minutes: model.snapshot?.chargeMinutes) }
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
    @State private var cloudCode = ""
    @State private var serverName = "Мой сервер"
    @State private var profiles = SharedStore.loadCloudProfiles()
    @State private var renameProfile: CloudProfile?
    @State private var renameText = ""
    @State private var renaming = false
    var body: some View {
        NavigationStack {
            Form {
                Section("Сохранённые серверы") {
                    if profiles.isEmpty { Text("Добавьте сервер один раз — код сохранится для следующих подключений.").font(.caption).foregroundStyle(.secondary) }
                    ForEach(profiles) { profile in
                        HStack {
                            VStack(alignment: .leading, spacing: 3) {
                                Text(profile.name).font(.headline)
                                Text(URL(string: profile.config.url)?.host ?? "Сервер").font(.caption).foregroundStyle(.secondary)
                            }
                            Spacer()
                            Button("Подключить") { if model.selectCloudProfile(profile) { dismiss() } }.buttonStyle(.bordered)
                            Menu {
                                Button("Переименовать") { renameProfile = profile; renameText = profile.name; renaming = true }
                                Button("Удалить", role: .destructive) { model.deleteCloudProfile(profile); profiles = SharedStore.loadCloudProfiles() }
                            } label: { Image(systemName: "ellipsis").padding(8) }
                        }
                    }
                }
                Section("Новое серверное подключение") {
                    TextField("Название сервера", text: $serverName)
                    SecureField("Код GLASS1 из установщика", text: $cloudCode).textInputAutocapitalization(.never).autocorrectionDisabled()
                    Button("Подключить сервер") { if model.connectCloud(code: cloudCode, name: serverName) { cloudCode = ""; dismiss() } }
                    Text("Код содержит адрес, ключ доступа и отпечаток TLS-сертификата. Храните его как пароль. Телефон не переключает логгер с VPS.").font(.caption).foregroundStyle(.secondary)
                }
                Section("Домашний Wi‑Fi · без VPS") {
                    TextField("IP логгера", text: $ip).keyboardType(.decimalPad)
                    TextField("Номер модуля", text: $pn).textInputAutocapitalization(.never).autocorrectionDisabled()
                    Text("Прямое подключение переключит логгер с сервера на iPhone. Обновление работает только при открытом приложении.").font(.caption).foregroundStyle(.secondary)
                    Button("Переключить логгер на iPhone") { model.connect(ip: ip.trimmingCharacters(in: .whitespaces), pn: pn.trimmingCharacters(in: .whitespaces)); dismiss() }
                }
                Section("Виджет") {
                    Text("С сервером виджет получает данные даже при закрытом приложении. Обновления не ежесекундные: график определяет iOS, ориентировочно раз в 15–60 минут. Время измерения всегда указано.")
                    Text("Добавьте Glass Energy на экран Домой. В большом размере видны резерв и потоки энергии.").font(.caption).foregroundStyle(.secondary)
                }
                Section { Button("Остановить обновление экрана") { model.stop(); dismiss() }
                    Button("Посмотреть демонстрацию") { model.demo(); dismiss() } }
                if !model.status.isEmpty { Section { Text(model.status).font(.caption) } }
            }.navigationTitle("Подключение").navigationBarTitleDisplayMode(.inline)
             .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Готово") { dismiss() } } }
        }.preferredColorScheme(.dark)
        .alert("Название сервера", isPresented: $renaming) {
            TextField("Название", text: $renameText)
            Button("Сохранить") {
                if let profile = renameProfile {
                    do { try SharedStore.renameCloudProfile(profile, name: renameText); profiles = SharedStore.loadCloudProfiles() }
                    catch { model.status = error.localizedDescription }
                }
            }
            Button("Отмена", role: .cancel) { }
        }
    }
}


struct BatteryHistoryView: View {
    @EnvironmentObject var model: EnergyModel
    @State private var hours = 24
    @State private var pendingMark: String?
    @State private var confirming = false
    private func points(field: Int) -> [(point: HistoryPoint, value: Double, group: Int)] {
        var result: [(HistoryPoint,Double,Int)] = []; var previous: Double?; var group = 0
        let minimum = Date().timeIntervalSince1970-Double(hours)*3600
        for point in model.history?.samples ?? [] where point.ts >= minimum {
            let value: Double? = field == 0 ? point.voltage : field == 1 ? point.soc : point.battery
            guard let value, value.isFinite else { group += 1; continue }
            if let previous, point.ts-previous > max(30,(model.history?.resolution_seconds ?? 5)*2.5) { group += 1 }
            result.append((point,value,group)); previous = point.ts
        }
        return result
    }
    var body: some View {
        ScrollView {
            VStack(alignment:.leading,spacing:18) {
                Picker("Период",selection:$hours) { Text("1 ч").tag(1);Text("6 ч").tag(6);Text("24 ч").tag(24);Text("7 д").tag(168) }.pickerStyle(.segmented)
                Text(model.historyStatus).font(.caption).foregroundStyle(.secondary)
                ForEach(0..<3) { field in
                    EnergyCard {
                        VStack(alignment:.leading) {
                            Text(["Напряжение · В","Процент инвертора · %","Батарея · Вт (+ заряд / − разряд)"][field]).font(.headline)
                            let rows = points(field:field)
                            if rows.count < 2 { Text("Ожидаем накопления данных").frame(height:160) }
                            else {
                                Chart(Array(rows.enumerated()),id:\.offset) { entry in
                                    LineMark(x:.value("Время",entry.element.point.date),y:.value("Значение",entry.element.value),series:.value("Участок",entry.element.group))
                                        .foregroundStyle(Color.energyOrange)
                                }.chartXScale(domain:Date().addingTimeInterval(-Double(hours)*3600)...Date()).frame(height:170)
                            }
                        }
                    }
                }
                if let snapshot = model.snapshot {
                    if let observed = snapshot.observedHours { Text("Накоплено измерений: \(observed, specifier: "%.1f") ч · подходящих завершённых циклов: \(snapshot.matchingCycles ?? 0)").font(.caption) }
                    if let method = snapshot.forecastMethod { Text("Основа прогноза: \(method)").font(.caption).foregroundStyle(.secondary) }
                }
                Text("Пропуски связи не заполняются. На больших периодах показаны усреднённые значения. Процент инвертора служит для сравнения: прогноз рассчитывается по напряжению, измеренной энергии и отмеченным завершениям циклов.").font(.caption).foregroundStyle(.secondary)
                EnergyCard {
                    VStack(alignment:.leading,spacing:12) {
                        Text("Уточнение прогноза").font(.headline)
                        Text("Отмечайте только проверенные состояния при обычной работе. Пока подходящих завершённых циклов мало, прогноз имеет низкую точность.").font(.caption).foregroundStyle(.secondary)
                        Button("Подтвердить полный заряд") { pendingMark = "full"; confirming = true }
                        Button("Отметить окончание разряда") { pendingMark = "empty"; confirming = true }
                        Button("Отменить последнюю отметку") { pendingMark = "undo"; confirming = true }
                    }.disabled(model.marking)
                }
            }.padding(18)
        }.background(Color.energyBackground).navigationTitle("История батареи").navigationBarTitleDisplayMode(.inline)
         .confirmationDialog("Сохранить отметку на сервере?",isPresented:$confirming,titleVisibility:.visible) {
             Button("Подтвердить") { if let kind = pendingMark { model.mark(kind) } }
             Button("Отмена",role:.cancel) { }
         } message: { Text(pendingMark == "full" ? "Батарея действительно полностью заряжена? Одного значения 100% на инверторе недостаточно." : pendingMark == "empty" ? "Только что произошло реальное отключение из-за разряда? Отметка изменит основу прогноза." : "Последняя отметка будет удалена из обучения прогноза.") }
    }
}
