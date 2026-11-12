import SwiftUI

extension Color {
    static let energyOrange = Color(red: 1, green: 0.43, blue: 0.22)
    static let energyBackground = Color(red: 0.045, green: 0.05, blue: 0.06)
    static let energyCard = Color(red: 0.085, green: 0.09, blue: 0.10)
}
struct EnergyCard<Content: View>: View {
    @ViewBuilder var content: Content
    var body: some View {
        content.padding(20).frame(maxWidth: .infinity, alignment: .leading)
            .background(LinearGradient(colors: [.energyCard, .energyBackground], startPoint: .topLeading, endPoint: .bottomTrailing), in: RoundedRectangle(cornerRadius: 20))
    }
}
struct BatteryRing: View {
    let percent: Double?
    var compact = false
    var body: some View {
        ZStack {
            Circle().stroke(.white.opacity(0.08), lineWidth: compact ? 5 : 7)
            if let percent {
                Circle().trim(from: 0, to: max(0, min(1, percent/100)))
                    .stroke(Color.energyOrange, style: StrokeStyle(lineWidth: compact ? 5 : 7, lineCap: .round)).rotationEffect(.degrees(-90))
            }
            VStack(spacing: 5) {
                Text(energyNumber(percent, suffix: "%")).font(.system(size: compact ? 26 : 40, weight: .regular, design: .rounded)).minimumScaleFactor(0.6).lineLimit(1)
                if !compact { Text("уровень заряда").font(.caption).foregroundStyle(.secondary) }
            }.padding(compact ? 10 : 18)
        }.accessibilityElement(children: .ignore).accessibilityLabel("Заряд: \(energyNumber(percent, suffix: "%"))")
    }
}
struct EnergyNode: View {
    let title: String; let symbol: String; let watts: Double?
    var body: some View {
        VStack(spacing: 5) {
            Image(systemName: symbol).font(.system(size: 20)).foregroundStyle(Color.energyOrange)
                .frame(width: 42, height: 42).background(Color.energyCard, in: RoundedRectangle(cornerRadius: 12))
            Text(title).font(.caption).foregroundStyle(.secondary)
            Text(energyNumber(watts.map(abs), suffix: "Вт")).font(.system(size: 20, weight: .semibold)).minimumScaleFactor(0.65).lineLimit(1)
        }.frame(width: 102).background(Color.energyCard)
    }
}
struct FlowDiagram: View {
    let snapshot: EnergySnapshot?
    var body: some View {
        GeometryReader { geometry in
            let w = geometry.size.width, h = geometry.size.height
            ZStack {
                Path { path in
                    path.move(to: CGPoint(x: w/2, y: 43)); path.addLine(to: CGPoint(x: w/2, y: h-68))
                    path.move(to: CGPoint(x: 50, y: h/2-8)); path.addLine(to: CGPoint(x: w-50, y: h/2-8))
                }.stroke(Color.energyOrange.opacity(0.35), style: StrokeStyle(lineWidth: 1.5, dash: [4,5]))
                EnergyNode(title: "Солнце", symbol: "sun.max", watts: snapshot?.value("pv_power")).position(x: w/2, y: 43)
                EnergyNode(title: "Сеть", symbol: "powerplug", watts: snapshot?.value("grid_power")).position(x: 51, y: h/2+10)
                EnergyNode(title: "Дом", symbol: "house", watts: snapshot?.value("output_power")).position(x: w-51, y: h/2+10)
                Image(systemName: "bolt.fill").font(.system(size: 26)).foregroundStyle(Color.energyOrange)
                    .frame(width: 56, height: 56).background(Color(red: 0.20, green: 0.12, blue: 0.09), in: RoundedRectangle(cornerRadius: 16)).position(x: w/2, y: h/2-8)
                EnergyNode(title: (snapshot?.batteryPower ?? 0) > 20 ? "В батарею" : "Из батареи", symbol: "battery.75percent", watts: snapshot?.value("battery_average_power")).position(x: w/2, y: h-43)
            }
        }.frame(height: 275)
    }
}
struct EstimateText: View {
    let label: String; let minutes: Double?
    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(label).font(.caption).foregroundStyle(.secondary)
            Text(durationWords(minutes)).font(.system(size: 20, weight: .semibold)).minimumScaleFactor(0.7).lineLimit(1)
        }
    }
}
