import SwiftUI
import UIKit

extension Color {
    static let energyOrange = Color(red: 1, green: 0.43, blue: 0.23)
    static let energyBackground = Color(uiColor: UIColor { $0.userInterfaceStyle == .dark ? UIColor(red:0.035,green:0.043,blue:0.055,alpha:1) : UIColor(red:0.95,green:0.95,blue:0.97,alpha:1) })
    static let energyCard = Color(uiColor: UIColor { $0.userInterfaceStyle == .dark ? UIColor(red:0.085,green:0.095,blue:0.115,alpha:1) : .white })
}
struct EnergyCard<Content: View>: View {
    var padding: CGFloat = 16
    @ViewBuilder var content: Content
    var body: some View {
        content.frame(maxWidth:.infinity,alignment:.leading).padding(padding)
            .background(LinearGradient(colors:[.energyCard,.energyCard.opacity(0.72)],startPoint:.topLeading,endPoint:.bottomTrailing),in:RoundedRectangle(cornerRadius:24,style:.continuous))
            .overlay(RoundedRectangle(cornerRadius:24,style:.continuous).strokeBorder(.primary.opacity(0.055),lineWidth:0.7))
    }
}
struct BatteryRing: View {
    let percent: Double?
    var compact = false
    var body: some View {
        GeometryReader { proxy in
            let side = min(proxy.size.width,proxy.size.height)
            ZStack {
                Circle().stroke(.primary.opacity(0.07),lineWidth:compact ? 5 : 6)
                if let percent {
                    Circle().trim(from:0,to:max(0,min(1,percent/100)))
                        .stroke(Color.energyOrange,style:StrokeStyle(lineWidth:compact ? 5 : 6,lineCap:.round)).rotationEffect(.degrees(-90))
                }
                Text(energyNumber(percent,suffix:"%")).font(.system(size:side*0.245,weight:.medium,design:.rounded))
                    .monospacedDigit().lineLimit(1).minimumScaleFactor(0.7).padding(side*0.14)
            }.padding(4).frame(width:proxy.size.width,height:proxy.size.height)
        }.accessibilityElement(children:.ignore).accessibilityLabel("Заряд: \(energyNumber(percent,suffix:"%"))")
    }
}
struct EnergyNode: View {
    let title:String
    let symbol:String
    let watts:Double?
    var small = false
    var body: some View {
        VStack(spacing:3) {
            Image(systemName:symbol).font(.system(size:small ? 19 : 23,weight:.medium)).foregroundStyle(Color.energyOrange)
            Text(title).font(.system(size:small ? 11 : 13)).foregroundStyle(.secondary).lineLimit(1)
            Text(energyNumber(watts.map(abs),suffix:"Вт")).font(.system(size:small ? 18 : 22,weight:.semibold,design:.rounded)).monospacedDigit().lineLimit(1).minimumScaleFactor(0.65)
        }.frame(width:small ? 78 : 92).accessibilityElement(children:.combine)
    }
}
struct FlowDiagram: View {
    let snapshot:EnergySnapshot?
    var compact = false
    var height:CGFloat? = nil
    var body: some View {
        GeometryReader { proxy in
            let width = proxy.size.width, height = proxy.size.height
            let center = CGPoint(x:width/2,y:height/2)
            ZStack {
                Path { path in
                    path.move(to:CGPoint(x:width/2,y:51));path.addLine(to:CGPoint(x:width/2,y:height-51))
                    path.move(to:CGPoint(x:78,y:height/2));path.addLine(to:CGPoint(x:width-78,y:height/2))
                }.stroke(Color.energyOrange.opacity(0.24),style:StrokeStyle(lineWidth:1.3,dash:[3,5]))
                Image(systemName:"bolt.fill").font(.system(size:compact ? 18 : 22,weight:.semibold)).foregroundStyle(Color.energyOrange)
                    .frame(width:compact ? 36 : 47,height:compact ? 36 : 47).background(Color.energyOrange.opacity(0.10),in:RoundedRectangle(cornerRadius:16,style:.continuous))
                    .overlay(RoundedRectangle(cornerRadius:16).strokeBorder(Color.energyOrange.opacity(0.2),lineWidth:0.7)).position(center)
                EnergyNode(title:"Солнце",symbol:"sun.max",watts:snapshot?.value("pv_power"),small:compact).position(x:width/2,y:compact ? 30 : 35)
                EnergyNode(title:"Сеть",symbol:"powerplug",watts:snapshot?.value("grid_power"),small:compact).position(x:43,y:height/2)
                EnergyNode(title:"Дом",symbol:"house",watts:snapshot?.value("output_power"),small:compact).position(x:width-43,y:height/2)
                EnergyNode(title:(snapshot?.batteryPower ?? 0)>20 ? "В батарею" : "Из батареи",symbol:"battery.75percent",watts:snapshot?.value("battery_average_power"),small:compact).position(x:width/2,y:height-(compact ? 30 : 35))
            }
        }.frame(height:height ?? (compact ? 166 : 186))
    }
}
struct EstimateText: View {
    let label:String
    let minutes:Double?
    var body: some View {
        VStack(alignment:.leading,spacing:4) {
            Text(label).font(.caption).foregroundStyle(.secondary)
            Text(durationWords(minutes)).font(.system(size:20,weight:.semibold,design:.rounded)).lineLimit(1).minimumScaleFactor(0.65)
        }
    }
}
struct GlassDockSurface: ViewModifier {
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @ViewBuilder func body(content:Content)->some View {
        if reduceTransparency { content.background(Color.energyCard,in:Capsule()).overlay(Capsule().strokeBorder(.primary.opacity(0.10),lineWidth:0.7)) }
        else {
            #if compiler(>=6.2)
            if #available(iOS 26.0,*) { content.glassEffect(.regular,in:Capsule()) }
            else { fallback(content) }
            #else
            fallback(content)
            #endif
        }
    }
    private func fallback(_ content:Content)->some View {
        content.background(.ultraThinMaterial,in:Capsule())
            .overlay(Capsule().strokeBorder(LinearGradient(colors:[.white.opacity(0.22),.white.opacity(0.04)],startPoint:.topLeading,endPoint:.bottomTrailing),lineWidth:0.8))
    }
}

enum EnergyWidgetSize:Equatable { case small,medium,large }
// Shared by WidgetKit and the simulator preview: the same content and sizing.
struct EnergyWidgetContent: View {
    let snapshot:EnergySnapshot?
    let size:EnergyWidgetSize
    var date = Date()
    var fetchFailed = false
    private var outdated:Bool { guard let s=snapshot else{return true};return !s.demo && (fetchFailed || s.cloudConnected==false || date.timeIntervalSince(s.timestamp)>1800) }
    private var runtime:String {
        guard let s=snapshot,!outdated else{return "—"}
        if s.gridSupportingHome{return "Питание от сети"}
        return s.displayedRuntimeMinutes.map { durationWords($0) } ?? "Мало данных"
    }
    var body: some View {
        if let s=snapshot {
            VStack(alignment:.leading,spacing:size == .large ? 12 : 6) {
                HStack(spacing:5) {
                    Image(systemName:"bolt.fill").foregroundStyle(Color.energyOrange).font(.system(size:11))
                    Text(size == .small ? "Резерв" : "Glass Energy").font(.system(size:12,weight:.semibold))
                    Spacer(minLength:0)
                    if size != .small { Text(energyNumber(s.value("battery_voltage"),suffix:"В",decimals:1)).font(.system(size:12,weight:.medium)).monospacedDigit() }
                }
                if size == .small {
                    BatteryRing(percent:s.percent,compact:true).frame(width:66,height:66).frame(maxWidth:.infinity)
                    Text(energyNumber(s.value("battery_voltage"),suffix:"В",decimals:1)).font(.system(size:12,weight:.semibold)).frame(maxWidth:.infinity)
                } else {
                    HStack(spacing:14) {
                        BatteryRing(percent:s.percent,compact:true).frame(width:size == .large ? 99 : 77,height:size == .large ? 99 : 77)
                        VStack(alignment:.leading,spacing:5) {
                            Text(outdated ? "Последние данные" : s.status).font(.system(size:11,weight:.medium)).foregroundStyle(outdated ? Color.secondary : .energyOrange).lineLimit(1).minimumScaleFactor(0.75)
                            Text(runtime).font(.system(size:s.gridSupportingHome ? 18 : 21,weight:.semibold,design:.rounded)).lineLimit(2).minimumScaleFactor(0.7)
                            if !s.gridSupportingHome { Text("Оценка резерва").font(.system(size:10)).foregroundStyle(.secondary) }
                            if size == .medium { Text("Дом \(energyNumber(s.value("output_power"),suffix:"Вт")) · PV \(energyNumber(s.value("pv_power"),suffix:"Вт"))").font(.system(size:10)).foregroundStyle(.secondary).lineLimit(1).minimumScaleFactor(0.75) }
                        }.frame(maxWidth:.infinity,alignment:.leading)
                    }
                }
                if size == .large {
                    Divider().opacity(0.35)
                    HStack(spacing:0) {
                        widgetWatts("Дом","house",s.value("output_power"))
                        widgetWatts("Солнце","sun.max",s.value("pv_power"))
                        widgetWatts("Сеть","powerplug",s.value("grid_power"))
                        widgetWatts("Батарея","battery.75percent",s.value("battery_average_power"))
                    }
                    HStack {
                        Label(energyNumber(s.value("output_voltage"),suffix:"В",decimals:1),systemImage:"waveform.path")
                        Spacer()
                        Label(energyNumber(s.value("inverter_temperature"),suffix:"°C"),systemImage:"thermometer.medium")
                    }.font(.system(size:11)).foregroundStyle(.secondary)
                }
                HStack(spacing:4) {
                    Image(systemName:outdated ? "clock.badge.exclamationmark" : "clock")
                    Text(s.demo ? "Демо" : outdated ? "Нет связи · снимок" : "Снимок")
                    Text(s.timestamp,style:.time)
                }.font(.system(size:9)).foregroundStyle(.secondary).lineLimit(1).minimumScaleFactor(0.75)
            }.opacity(outdated ? 0.72 : 1)
        } else {
            VStack(alignment:.leading,spacing:10) {
                Label("Glass Energy",systemImage:"bolt.fill").font(.headline).foregroundStyle(Color.energyOrange)
                Text("Подключите сервер в приложении").font(.caption).foregroundStyle(.secondary)
            }
        }
    }
    private func widgetWatts(_ title:String,_ icon:String,_ watts:Double?)->some View {
        VStack(spacing:5) {
            Image(systemName:icon).font(.system(size:14)).foregroundStyle(Color.energyOrange)
            Text(energyNumber(watts.map(abs),suffix:"Вт")).font(.system(size:13,weight:.semibold,design:.rounded)).lineLimit(1).minimumScaleFactor(0.7)
            Text(title).font(.system(size:9)).foregroundStyle(.secondary)
        }.frame(maxWidth:.infinity)
    }
}
