import SwiftUI
import WidgetKit
import Charts
import UIKit

@MainActor final class EnergyModel: ObservableObject {
    @Published var snapshot = SharedStore.load()
    @Published var status = "Подключите сервер или домашний Wi‑Fi"
    @Published var widgetError: String?
    @Published var connected = false
    @Published var history: ServerHistory?
    @Published var historyStatus = "История загружается с VPS"
    @Published var marking = false
    @Published var refreshing = false
    @Published var paused = false
    let collector = LocalCollector()
    let outageActivity = OutageActivityController()
    private var widgetReload = Date.distantPast
    private var cloudTask: Task<Void, Never>?
    private var generation = UUID()
    init() {
        collector.onStatus = { [weak self] text in self?.status = text }
        collector.onSnapshot = { [weak self] snapshot in self?.receive(snapshot) }
        if CommandLine.arguments.contains("--demo") { demo() }
    }
    private func receive(_ sample: EnergySnapshot) {
        if let previous=snapshot,!previous.demo,!sample.demo,sample.timestamp<previous.timestamp{return}
        snapshot = sample
        outageActivity.receive(sample)
        do {
            try SharedStore.save(sample)
            widgetError = SharedStore.directory == nil ? "Общее хранилище недоступно: приложение работает, но настройки виджету не переданы. Проверьте App Groups при подписи." : nil
        } catch { widgetError = error.localizedDescription }
        if Date().timeIntervalSince(widgetReload) >= 30 {
            widgetReload = Date(); WidgetCenter.shared.reloadAllTimelines()
        }
    }
    func connect(ip: String, pn: String) {
        paused = false; stop(); SharedStore.disableCloud()
        outageActivity.useStation("local:" + ip)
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
        outageActivity.useStation(config.url)
        paused = false; stop(); snapshot = nil; connected = true; status = "Подключаемся к серверу…"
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
                        self.historyStatus = "История временно недоступна. Потяните экран вниз, чтобы повторить загрузку."
                    }
                    historyDue = Date().addingTimeInterval(300)
                }
                do { try await Task.sleep(nanoseconds: 5_000_000_000) } catch { return }
            }
        }
    }
    func mark(_ kind: String) {
        guard snapshot?.demo != true else {historyStatus="В деморежиме отметки не сохраняются";return}
        guard let config = SharedStore.loadCloudConfig(), config.enabled else { historyStatus = "Подключите VPS"; return }
        marking = true
        Task {
            defer { marking = false }
            do { try await CloudClient.mark(config,kind:kind); historyStatus = "Отметка сохранена на VPS. Прогноз обновится со следующим измерением." }
            catch { historyStatus = error.localizedDescription }
        }
    }
    func resume() {
        guard !paused,snapshot?.demo != true else{return}
        if let config = SharedStore.loadCloudConfig(), config.enabled { startCloud(config) }
    }
    func stop() {
        generation = UUID(); cloudTask?.cancel(); cloudTask = nil
        collector.stop(); connected = false; status = snapshot?.demo == true ? "Демонстрация · не текущие показания" : "Обновление экрана остановлено"
        WidgetCenter.shared.reloadAllTimelines()
    }
    func refresh() async {
        guard !refreshing,snapshot?.demo != true else{return}
        guard let config=SharedStore.loadCloudConfig(),config.enabled else{status="Добавьте сервер в настройках";return}
        refreshing=true;defer{refreshing=false};let run=generation
        do {
            let fresh=try await CloudClient.fetch(config)
            guard run==generation else{return}
            if let fresh{receive(fresh);status=fresh.stale() ? "Сервер на связи · ждём логгер" : "На связи · сервер"}
            let archive=try await CloudClient.history(config)
            guard run==generation else{return};history=archive;historyStatus="История с сервера"
        }catch{if run==generation{status="Не удалось обновить данные"}}
    }
    func pause() {paused=true;stop()}
    func demo() {
        stop();paused=false;snapshot = .designPreview;status="Демонстрация · не текущие показания"
        let end=Date().timeIntervalSince1970
        let rows=(0...288).filter{!(120...132).contains($0)}.map { i -> HistoryPoint in
            let t=Double(i)
            return HistoryPoint(ts:end-86400+t*300,load:420+70*sin(t/9),pv:max(0,800*sin((t-60)/170*Double.pi)),grid:0,battery:-540+60*sin(t/12),voltage:26.3+0.4*sin(t/60),soc:78+9*sin(t/60))
        }
        history=ServerHistory(schema_version:1,resolution_seconds:300,samples:rows);historyStatus="Демоистория · не измерения вашей станции"
    }
}

@main struct GlassEnergyApp: App {
    @StateObject private var model=EnergyModel()
    @Environment(\.scenePhase) private var phase
    @AppStorage("appearance") private var appearance="dark"
    private var scheme:ColorScheme? {appearance=="system" ? nil : appearance=="light" ? .light : .dark}
    var body:some Scene {
        WindowGroup { AppShell().environmentObject(model).preferredColorScheme(scheme).tint(.energyOrange) }
            .onChange(of:phase,initial:true){_,value in
                if value == .background{model.stop()}
                if value == .active{model.resume()}
            }
    }
}
enum EnergyTab:String,CaseIterable {
    case overview,history,device,settings
    var title:String {switch self{case .overview:return "Обзор";case .history:return "История";case .device:return "Станция";case .settings:return "Настройки"}}
    var icon:String {switch self{case .overview:return "square.grid.2x2.fill";case .history:return "chart.xyaxis.line";case .device:return "bolt.horizontal.circle";case .settings:return "slider.horizontal.3"}}
}
struct AppShell:View {
    @State private var tab:EnergyTab = {
        if let i=CommandLine.arguments.firstIndex(of:"--preview-tab"),CommandLine.arguments.count>i+1{return EnergyTab(rawValue:CommandLine.arguments[i+1]) ?? .overview};return .overview
    }()
    var body:some View {
        Group {
            if CommandLine.arguments.contains("--preview-live") { OutagePreviewPage() }
            else if CommandLine.arguments.contains("--preview-widgets") { WidgetPreviewGallery() }
            else {
                TabView(selection:$tab) {
                    OverviewPage(openSettings:{tab = .settings},openDevice:{tab = .device})
                        .tabItem{Label("Обзор",systemImage:EnergyTab.overview.icon)}.tag(EnergyTab.overview)
                    HistoryPage()
                        .tabItem{Label("История",systemImage:EnergyTab.history.icon)}.tag(EnergyTab.history)
                    DevicePage()
                        .tabItem{Label("Станция",systemImage:EnergyTab.device.icon)}.tag(EnergyTab.device)
                    SettingsPage(onConnected:{tab = .overview})
                        .tabItem{Label("Настройки",systemImage:EnergyTab.settings.icon)}.tag(EnergyTab.settings)
                }.tint(.energyOrange)
                 .onOpenURL{url in if let host=url.host,let target=EnergyTab(rawValue:host){tab=target}}
            }
        }.background(Color.energyBackground.ignoresSafeArea())
    }
}

struct PageHeading:View {
    let title:String
    var subtitle="Домашняя станция"
    var body:some View {VStack(alignment:.leading,spacing:3){Text(subtitle).font(.system(size:13,weight:.medium)).foregroundStyle(.secondary);Text(title).font(.system(size:30,weight:.bold,design:.rounded)).tracking(-0.5)}.frame(maxWidth:.infinity,alignment:.leading)}
}
struct OverviewPage:View {
    @EnvironmentObject var model:EnergyModel
    let openSettings:()->Void
    let openDevice:()->Void
    var body:some View {
        GeometryReader { geometry in
            let compact=geometry.size.height<600
            TimelineView(.periodic(from:.now,by:5)){context in
                ScrollView {
                    VStack(spacing:12){
                        header
                        statusStrip(at:context.date)
                        if model.snapshot == nil {
                            EnergyCard {VStack(alignment:.leading,spacing:10){Text("Ваша энергия — под рукой").font(.headline);Text("Подключите домашнюю станцию, чтобы видеть заряд, потоки и историю.").font(.subheadline).foregroundStyle(.secondary);Button("Подключить сервер",action:openSettings).buttonStyle(.borderedProminent).foregroundStyle(.black)}}
                        }
                        reserve(at:context.date,compact:compact)
                        EnergyCard(padding:15){
                            VStack(spacing:7){HStack{Text("Потоки энергии").font(.system(size:16,weight:.semibold));Spacer();Text("Вт").font(.system(size:12)).foregroundStyle(.secondary)};FlowDiagram(snapshot:model.snapshot,compact:compact,height:compact ? 156 : 190)}
                        }.onTapGesture(perform:openDevice).accessibilityHint("Подробные показатели станции")
                        metrics

                    }.padding(.horizontal,18).padding(.top,8).padding(.bottom,4).frame(maxWidth:560).frame(maxWidth:.infinity)
                }.scrollIndicators(.hidden).refreshable{await model.refresh()}
            }
        }
    }
    private var header:some View {
        HStack {
            PageHeading(title:"Моя энергия")
            Button {Task{await model.refresh()}} label:{
                ZStack{Circle().fill(Color.energyCard);if model.refreshing{ProgressView().tint(.energyOrange)}else{Image(systemName:"arrow.clockwise").font(.system(size:17,weight:.medium)).foregroundStyle(Color.energyOrange)}}.frame(width:46,height:46)
            }.buttonStyle(.plain).disabled(model.refreshing || model.snapshot?.demo == true).accessibilityLabel("Обновить показания и историю")
        }
    }
    private func statusStrip(at date:Date)->some View {
        let s=model.snapshot
        let fresh=s.map{!$0.stale(at:date)} ?? false
        return HStack(spacing:6){
            Circle().fill(Color.energyOrange.opacity(fresh || s?.demo == true ? 1 : 0.45)).frame(width:5,height:5)
            Text(s?.demo == true ? "Демо · пример данных" : model.paused ? "Пауза" : fresh ? "На связи" : "Нет свежих данных").fontWeight(.medium)
            Spacer(minLength:8)
            if let s {Image(systemName:"clock");Text(s.timestamp.formatted(date:.omitted,time:.standard)).monospacedDigit()}
            else{Text("Подключение в настройках")}
        }.font(.system(size:12)).foregroundStyle(.secondary).padding(.horizontal,3)
    }
    private func reserve(at date:Date,compact:Bool)->some View {
        let s=model.snapshot
        let stale=s.map{!$0.demo && $0.stale(at:date)} ?? true
        return EnergyCard(padding:15){
            VStack(spacing:10){
                HStack{Text("Ваш резерв").font(.system(size:16,weight:.semibold));Spacer();Text(energyNumber(s?.value("battery_voltage"),suffix:"В",decimals:1)).font(.system(size:21,weight:.semibold,design:.rounded)).monospacedDigit()}
                HStack(spacing:18){
                    BatteryRing(percent:s?.percent).frame(width:compact ? 92 : 118,height:compact ? 92 : 118)
                    VStack(alignment:.leading,spacing:7){
                        Text(stale ? "Последнее измерение" : s?.status ?? "Ожидаем измерения").font(.system(size:16,weight:.semibold)).foregroundStyle(stale ? Color.secondary : .energyOrange).fixedSize(horizontal:false,vertical:true)
                        Text(energyNumber(s?.value("battery_average_power"),suffix:"Вт")).font(.system(size:29,weight:.semibold,design:.rounded)).monospacedDigit()
                        Text("Мощность батареи").font(.system(size:12)).foregroundStyle(.secondary)
                    }.frame(maxWidth:.infinity,alignment:.leading)
                }
                Rectangle().fill(.primary.opacity(0.07)).frame(height:0.6)
                HStack(alignment:.top,spacing:14){
                    estimate(s?.gridSupportingHome == true ? "Работа станции" : "При текущей нагрузке",stale ? "—" : s?.reserveHeadline ?? "—")
                    estimate(s?.chargeScenario == false ? "До полного заряда" : "Зарядка батареи",stale ? "—" : s?.chargeHeadline ?? "—")
                }
            }.opacity(stale ? 0.70 : 1)
        }.onTapGesture(perform:openDevice)
    }
    private func estimate(_ title:String,_ value:String)->some View {
        VStack(alignment:.leading,spacing:5){Text(title).font(.system(size:12)).foregroundStyle(.secondary).lineLimit(1).minimumScaleFactor(0.85);Text(value).font(.system(size:18,weight:.semibold,design:.rounded)).lineLimit(2).minimumScaleFactor(0.85)}.frame(maxWidth:.infinity,alignment:.leading)
    }
    private var metrics:some View {
        EnergyCard(padding:13){HStack(spacing:0){metric("Выход","output_voltage","В",1);metric("Частота","output_frequency","Гц",1);metric("Нагрузка","load_percent","%",0);metric("Температура","inverter_temperature","°C",0)}}
    }
    private func metric(_ title:String,_ key:String,_ unit:String,_ decimals:Int)->some View {
        VStack(spacing:5){Text(title).font(.system(size:11)).foregroundStyle(.secondary).lineLimit(1);Text(energyNumber(model.snapshot?.value(key),suffix:unit,decimals:decimals)).font(.system(size:17,weight:.semibold,design:.rounded)).lineLimit(1).minimumScaleFactor(0.65)}.frame(maxWidth:.infinity)
    }
}

struct HistoryPage:View {
    @EnvironmentObject var model:EnergyModel
    @State private var hours=24
    @State private var field=0
    @State private var pendingMark:String?
    @State private var confirming=false
    @State private var exportURL:URL?
    @State private var exportError=""
    private var rows:[HistoryPoint]{let start=Date().timeIntervalSince1970-Double(hours)*3600;return (model.history?.samples ?? []).filter{$0.ts>=start}}
    private var series:[PlotPoint]{
        var result:[PlotPoint]=[];var previous:Double?;var segment=0
        for row in rows {
            if let previous,row.ts-previous>max(30,(model.history?.resolution_seconds ?? 5)*2.5){segment += 1};previous=row.ts
            let values:[(String,Double?)] = field==0 ? [("Дом",row.load),("Солнце",row.pv),("Сеть",row.grid)] : field==1 ? [("Батарея",row.battery)] : field==2 ? [("Напряжение",row.voltage)] : [("Заряд",row.soc)]
            for (name,value) in values{if let value,value.isFinite{result.append(PlotPoint(date:row.date,value:value,name:name,segment:segment))}}
        };return result
    }
    var body:some View {
        ScrollView {
            VStack(alignment:.leading,spacing:16){
                PageHeading(title:"История",subtitle:"Данные вашей станции").padding(.bottom,2)
                HStack{ForEach([1,6,24,168],id:\.self){value in Button{hours=value;exportURL=nil}label:{Text(value==168 ? "7 дней" : "\(value) ч").font(.system(size:13,weight:.medium)).frame(maxWidth:.infinity).padding(.vertical,10).background(hours==value ? Color.energyOrange.opacity(0.16) : .clear,in:Capsule()).foregroundStyle(hours==value ? Color.energyOrange : .secondary)}.buttonStyle(.plain)}}
                    .padding(4).background(Color.energyCard,in:Capsule())
                EnergyCard {
                    VStack(alignment:.leading,spacing:16){
                        HStack{Text("Изменение показателей").font(.system(size:15,weight:.semibold));Spacer();Text(field==2 ? "В" : field==3 ? "%" : "Вт").font(.caption).foregroundStyle(.secondary)}
                        Picker("Показатель",selection:$field){Text("Потоки").tag(0);Text("Батарея").tag(1);Text("Вольты").tag(2);Text("Заряд").tag(3)}.pickerStyle(.segmented)
                        if series.count>1 {
                            Chart(series){point in
                                LineMark(x:.value("Время",point.date),y:.value("Значение",point.value),series:.value("Участок",point.name+String(point.segment)))
                                    .foregroundStyle(point.name=="Солнце" ? Color.orange.opacity(0.65) : point.name=="Сеть" ? Color.secondary.opacity(0.7) : .energyOrange).lineStyle(StrokeStyle(lineWidth:1.8))
                            }.chartXScale(domain:Date().addingTimeInterval(-Double(hours)*3600)...Date()).chartLegend(.hidden).frame(height:220)
                        }else{ContentUnavailableView("Пока нет истории",systemImage:"chart.xyaxis.line",description:Text("Архив появится после получения измерений с сервера.")).frame(height:220)}
                        if field==0{HStack(spacing:15){legend("Дом",.energyOrange);legend("Солнце",.orange.opacity(0.65));legend("Сеть",.secondary)}}
                    }
                }
                if let summary=HistorySummary.calculate(rows,maximumGap:max(30,(model.history?.resolution_seconds ?? 5)*2.5)) {
                    HStack(spacing:12){summaryCard("Потребление дома",String(format:"%.2f кВт·ч",summary.homeKWh).replacingOccurrences(of:".",with:","));summaryCard("Средняя нагрузка",energyNumber(summary.meanHomeWatts,suffix:"Вт"))}
                    Text("Приблизительно, по доступным измерениям. Пропуски не учитываются.").font(.caption2).foregroundStyle(.secondary)
                }
                forecastDetails
                HStack {
                    Button{export()}label:{Label("Экспорт CSV",systemImage:"square.and.arrow.up").font(.subheadline)}.disabled(rows.isEmpty)
                    Spacer()
                    if let exportURL {ShareLink(item:exportURL){Text("Поделиться").font(.subheadline)}}
                }
                if !exportError.isEmpty{Text(exportError).font(.caption).foregroundStyle(.secondary)}
                Text(model.historyStatus).font(.caption).foregroundStyle(.secondary)
                Text("Архив обновляется раз в 5 минут. На больших периодах точки усреднены; заметные разрывы связи не соединяются.").font(.caption2).foregroundStyle(.secondary)
            }.padding(18).frame(maxWidth:600).frame(maxWidth:.infinity)
        }.scrollIndicators(.hidden).refreshable{await model.refresh()}
         .confirmationDialog("Сохранить отметку на сервере?",isPresented:$confirming,titleVisibility:.visible){Button("Подтвердить"){if let pendingMark{model.mark(pendingMark)}};Button("Отмена",role:.cancel){}}
         message:{Text(pendingMark=="full" ? "Батарея действительно полностью заряжена? Одного значения 100% на инверторе недостаточно." : pendingMark=="empty" ? "Только что произошло реальное отключение из-за разряда?" : "Последняя отметка будет удалена из расчёта.")}
    }
    private var forecastDetails:some View {
        EnergyCard{VStack(alignment:.leading,spacing:12){
            Label("Точность прогноза",systemImage:"sparkle.magnifyingglass").font(.system(size:15,weight:.semibold))
            Text("Пока точность низкая").font(.subheadline.weight(.medium)).foregroundStyle(Color.energyOrange)
            if let s=model.snapshot{HStack{Text("\(s.observedHours ?? 0,specifier:"%.1f") ч измерений");Spacer();Text("Циклов: \(s.matchingCycles ?? 0)")}.font(.caption).foregroundStyle(.secondary)}
            Text("Расчёт использует напряжение, мощность и проверенные завершения циклов. Проценты инвертора показаны отдельно.").font(.caption).foregroundStyle(.secondary)
            DisclosureGroup("Уточнить по состоянию батареи"){
                VStack(alignment:.leading,spacing:12){Button("Подтвердить полный заряд"){pendingMark="full";confirming=true};Button("Отметить окончание разряда"){pendingMark="empty";confirming=true};Button("Отменить последнюю отметку"){pendingMark="undo";confirming=true};Text("Отмечайте только реальные состояния при обычной работе. Специально разряжать батарею не нужно.").font(.caption2).foregroundStyle(.secondary)}.padding(.top,10).disabled(model.marking || model.snapshot?.demo==true)
            }.font(.subheadline)
        }}
    }
    private func legend(_ name:String,_ color:Color)->some View{HStack(spacing:5){Circle().fill(color).frame(width:5,height:5);Text(name).font(.system(size:11)).foregroundStyle(.secondary)}}
    private func summaryCard(_ label:String,_ value:String)->some View{EnergyCard(padding:14){VStack(alignment:.leading,spacing:8){Text(label).font(.caption).foregroundStyle(.secondary);Text(value).font(.system(size:19,weight:.semibold,design:.rounded)).lineLimit(1).minimumScaleFactor(0.7)}}}
    private func export(){
        do {
            var csv="timestamp_utc,home_w,pv_w,grid_w,battery_w,battery_v,soc_percent\n"
            let formatter=ISO8601DateFormatter()
            for point in rows {csv += "\(formatter.string(from:point.date)),\(point.load),\(point.pv),\(point.grid),\(point.battery),\(point.voltage),\(point.soc.map{String($0)} ?? "")\n"}
            let url=FileManager.default.temporaryDirectory.appendingPathComponent("GlassEnergy-history.csv")
            try Data(csv.utf8).write(to:url,options:[.atomic,.completeFileProtectionUntilFirstUserAuthentication]);exportURL=url;exportError=""
        }catch{exportError="Не удалось подготовить CSV"}
    }
}
struct PlotPoint:Identifiable {var id:String{name+String(date.timeIntervalSince1970)};let date:Date;let value:Double;let name:String;let segment:Int}

struct DevicePage:View {
    @EnvironmentObject var model:EnergyModel
    var body:some View {
        ScrollView{VStack(alignment:.leading,spacing:16){
            PageHeading(title:"Станция",subtitle:"Подробные показатели")
            EnergyCard{VStack(alignment:.leading,spacing:10){Label(model.snapshot?.status ?? "Нет измерений",systemImage:"bolt.horizontal.circle").font(.headline).foregroundStyle(Color.energyOrange);Text(model.status).font(.caption).foregroundStyle(.secondary);if let date=model.snapshot?.timestamp{Text("Измерено \(date.formatted(date:.abbreviated,time:.standard))").font(.caption).foregroundStyle(.secondary)}}}
            group("Батарея",[("Напряжение","battery_voltage","В",1),("Мощность (+ заряд / − разряд)","battery_average_power","Вт",0),("Средний ток","battery_average_current","А",1),("Заряд инвертора","battery_percent","%",0)])
            group("Дом и сеть",[("Потребление дома","output_power","Вт",0),("Напряжение на выходе","output_voltage","В",1),("Частота","output_frequency","Гц",1),("Нагрузка","load_percent","%",0),("Мощность сети","grid_power","Вт",0),("Напряжение сети","grid_voltage","В",1)])
            group("Солнечные панели",[("Мощность","pv_power","Вт",0),("Напряжение","pv_voltage","В",1),("Ток","pv_current","А",1)])
            group("Инвертор",[("Температура","inverter_temperature","°C",0),("Температура DC/DC","dcdc_temperature","°C",0)])
            EnergyCard{VStack(alignment:.leading,spacing:9){Text("Баланс мощности").font(.headline);Text(energyNumber(model.snapshot?.powerBalance,suffix:"Вт")).font(.title2.bold().monospacedDigit());Text("Разность входящих и расходуемых мощностей. Включает потери и погрешность несинхронных измерений.").font(.caption).foregroundStyle(.secondary)}}
            if let s=model.snapshot{EnergyCard{VStack(alignment:.leading,spacing:10){Text("Сценарий зарядки").font(.headline);EstimateText(label:s.chargeScenario ? "Если заряжать на 60 А" : "При текущем токе",minutes:s.chargeMinutes);Text("Ориентировочно. Это расчёт, а не изменение тока зарядки инвертора.").font(.caption).foregroundStyle(.secondary)}}}
            if let error=model.widgetError{Text(error).font(.caption).foregroundStyle(.secondary)}
        }.padding(18).frame(maxWidth:600).frame(maxWidth:.infinity)}.scrollIndicators(.hidden).refreshable{await model.refresh()}
    }
    private func group(_ title:String,_ items:[(String,String,String,Int)])->some View {
        EnergyCard{VStack(alignment:.leading,spacing:13){Text(title).font(.system(size:15,weight:.semibold));ForEach(items.indices,id:\.self){i in HStack{Text(items[i].0).font(.system(size:12)).foregroundStyle(.secondary);Spacer(minLength:8);Text(energyNumber(model.snapshot?.value(items[i].1),suffix:items[i].2,decimals:items[i].3)).font(.system(size:14,weight:.semibold,design:.rounded)).monospacedDigit()}}}}
    }
}

struct SettingsPage:View {
    @EnvironmentObject var model:EnergyModel
    let onConnected:()->Void
    @AppStorage("appearance") private var appearance="dark"
    @AppStorage("loggerIP") private var ip="192.168.0.100"
    @AppStorage("loggerPN") private var pn=""
    @State private var profiles=SharedStore.loadCloudProfiles()
    @State private var code=""
    @State private var name="Домашняя станция"
    @State private var renameProfile:CloudProfile?
    @State private var renameText=""
    @State private var renaming=false
    @State private var directConfirm=false
    var body:some View {
        ScrollView{VStack(alignment:.leading,spacing:16){
            PageHeading(title:"Настройки",subtitle:"Всё для вашей станции")
            EnergyCard{VStack(alignment:.leading,spacing:14){
                Label("Мои серверы",systemImage:"server.rack").font(.system(size:15,weight:.semibold))
                if profiles.isEmpty{Text("Сохраните сервер один раз — код больше не понадобится вводить при каждом подключении.").font(.caption).foregroundStyle(.secondary)}
                ForEach(profiles){profile in
                    HStack(spacing:10){Image(systemName:"network").foregroundStyle(Color.energyOrange).frame(width:34,height:34).background(Color.energyOrange.opacity(0.10),in:Circle());VStack(alignment:.leading,spacing:3){Text(profile.name).font(.system(size:14,weight:.semibold));Text(URL(string:profile.config.url)?.host ?? "Сервер").font(.system(size:11)).foregroundStyle(.secondary)};Spacer(minLength:0);Menu{Button("Подключить"){if model.selectCloudProfile(profile){onConnected()}};Button("Переименовать"){renameProfile=profile;renameText=profile.name;renaming=true};Button("Удалить",role:.destructive){model.deleteCloudProfile(profile);profiles=SharedStore.loadCloudProfiles()}}label:{Image(systemName:"ellipsis").frame(width:36,height:44)}}
                }
                DisclosureGroup("Добавить сервер"){
                    VStack(spacing:12){TextField("Название",text:$name).textFieldStyle(.roundedBorder);SecureField("Код GLASS1",text:$code).textInputAutocapitalization(.never).autocorrectionDisabled().textFieldStyle(.roundedBorder);Button("Сохранить и подключить"){if model.connectCloud(code:code,name:name){code="";profiles=SharedStore.loadCloudProfiles();onConnected()}}.buttonStyle(.borderedProminent).foregroundStyle(.black).frame(maxWidth:.infinity);Text("Код содержит ключ доступа. Не публикуйте его.").font(.caption2).foregroundStyle(.secondary)}.padding(.top,12)
                }.font(.subheadline)
            }}
            OutageSettingsCard(controller:model.outageActivity)
            EnergyCard{VStack(alignment:.leading,spacing:14){Label("Внешний вид",systemImage:"circle.lefthalf.filled").font(.system(size:15,weight:.semibold));Picker("Оформление",selection:$appearance){Text("Система").tag("system");Text("Тёмное").tag("dark");Text("Светлое").tag("light")}.pickerStyle(.segmented)}}
            EnergyCard{VStack(alignment:.leading,spacing:12){Label("Обновление",systemImage:"arrow.triangle.2.circlepath").font(.system(size:15,weight:.semibold));Text("На экране — каждые 5 секунд. История — раз в 5 минут. Сервер продолжает сбор при закрытом приложении.").font(.caption).foregroundStyle(.secondary);Button(model.paused ? "Возобновить обновление экрана" : "Приостановить обновление экрана"){if model.paused{model.paused=false;model.resume()}else{model.pause()}}.font(.subheadline)}}
            EnergyCard{VStack(alignment:.leading,spacing:12){Label("Виджеты",systemImage:"rectangle.grid.1x2").font(.system(size:15,weight:.semibold));Text("Удерживайте экран Домой → Изменить → Добавить виджет → Glass Energy. Доступны три размера и виджеты экрана блокировки.").font(.caption).foregroundStyle(.secondary);Text("Виджет сам запрашивает показания с сервера. Запрошенный интервал — 5 минут; фактический график выбирает iOS. Всегда проверяйте время снимка.").font(.caption2).foregroundStyle(.secondary);if let error=model.widgetError{Text(error).font(.caption2).foregroundStyle(.secondary)}}}
            EnergyCard{DisclosureGroup("Прямое домашнее подключение"){
                VStack(alignment:.leading,spacing:12){TextField("IP логгера",text:$ip).keyboardType(.decimalPad).textFieldStyle(.roundedBorder);TextField("Номер модуля",text:$pn).textInputAutocapitalization(.never).autocorrectionDisabled().textFieldStyle(.roundedBorder);Text("Переключает логгер с VPS на iPhone и работает только при открытом приложении.").font(.caption).foregroundStyle(.secondary);Button("Переключить на прямой Wi-Fi"){directConfirm=true}}.padding(.top,12)
            }.font(.subheadline)}
            Button("Посмотреть деморежим"){model.demo();onConnected()}.font(.subheadline).frame(maxWidth:.infinity).padding(14)
            Text(model.status).font(.caption).foregroundStyle(.secondary)
            Text("Glass Energy · \(Bundle.main.object(forInfoDictionaryKey:"CFBundleShortVersionString") as? String ?? "0.5")").font(.caption2).foregroundStyle(.tertiary).frame(maxWidth:.infinity)
        }.padding(18).frame(maxWidth:600).frame(maxWidth:.infinity)}.scrollIndicators(.hidden)
         .alert("Название сервера",isPresented:$renaming){TextField("Название",text:$renameText);Button("Сохранить"){if let profile=renameProfile{do{try SharedStore.renameCloudProfile(profile,name:renameText);profiles=SharedStore.loadCloudProfiles()}catch{model.status=error.localizedDescription}}};Button("Отмена",role:.cancel){}}
         .confirmationDialog("Переключить логгер с VPS на телефон?",isPresented:$directConfirm,titleVisibility:.visible){Button("Переключить"){model.connect(ip:ip.trimmingCharacters(in:.whitespaces),pn:pn.trimmingCharacters(in:.whitespaces));onConnected()};Button("Отмена",role:.cancel){}}
    }
}
struct WidgetPreviewGallery:View {
    var body:some View {
        ScrollView{VStack(alignment:.leading,spacing:14){
            PageHeading(title:"Виджеты",subtitle:"Демонстрация · не текущие данные")
            HStack(spacing:15){EnergyWidgetContent(snapshot:.designPreview,size:.small).padding(15).frame(width:158,height:158).background(Color.energyCard,in:RoundedRectangle(cornerRadius:24));VStack(alignment:.leading,spacing:8){Text("Всегда под рукой").font(.headline);Text("Резерв, потоки и время снимка на экране Домой.").font(.caption).foregroundStyle(.secondary)}}
            EnergyWidgetContent(snapshot:.designPreview,size:.medium).padding(16).frame(height:158).background(Color.energyCard,in:RoundedRectangle(cornerRadius:24))
            EnergyWidgetContent(snapshot:.designPreview,size:.large).padding(18).frame(height:290).background(Color.energyCard,in:RoundedRectangle(cornerRadius:26))
        }.padding(20)}.background(Color.energyBackground).toolbar(.hidden,for:.navigationBar)
    }
}

struct OutagePreviewPage:View {
    private var state:OutageActivityAttributes.ContentState {
        .init(phase:"outage",measurementTimestamp:Date().timeIntervalSince1970,observedSince:Date().addingTimeInterval(-600).timeIntervalSince1970,percent:78,loadWatts:472,runtimeMinutes:225)
    }
    var body:some View {
        ScrollView { VStack(alignment:.leading,spacing:22){
            PageHeading(title:"Карточка отключения",subtitle:"Предпросмотр · не событие вашей станции")
            HStack{Image(systemName:"bolt.fill").foregroundStyle(Color.energyOrange);Spacer();Text("78 %").monospacedDigit()}.padding(.horizontal,22).frame(width:240,height:52).background(.black,in:Capsule()).frame(maxWidth:.infinity)
            Text("Экран блокировки").font(.headline)
            OutageCardView(state:state).background(Color.energyCard,in:RoundedRectangle(cornerRadius:24))
            Text("Если приложение закрыто и данные перестали поступать").font(.subheadline).foregroundStyle(.secondary)
            OutageCardView(state:state,stale:true).background(Color.energyCard,in:RoundedRectangle(cornerRadius:24))
            Text("Одна карточка на отключение. Возврат сети или зарядка закрывают её. Обычные уведомления и звуки не отправляются.").font(.subheadline).foregroundStyle(.secondary)
        }.padding(18)}.background(Color.energyBackground)
    }
}
