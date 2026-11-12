import Foundation
import Network
import Darwin

// Only FC03 reads; the sole UDP command selects the callback destination.
// The logger connects to TCP 8899 on this iPhone. No router forwarding is needed.
@MainActor final class LocalCollector {
    var onSnapshot: ((EnergySnapshot) -> Void)?
    var onStatus: ((String) -> Void)?
    private var listener: NWListener?
    private var connection: NWConnection?
    private var sessionTask: Task<Void, Never>?
    private var callbackTask: Task<Void, Never>?
    private var estimator = EnergyEstimator()
    private let queue = DispatchQueue(label: "GlassEnergy.logger")
    private var generation = UUID()
    private var loggerIP = "192.168.0.119", expectedPN = "E50000253990808091"
    private let schema: Modbus.Schema?
    init() {
        schema = Bundle.main.url(forResource: "registers", withExtension: "json")
            .flatMap { try? Data(contentsOf: $0) }
            .flatMap { try? JSONDecoder().decode(Modbus.Schema.self, from: $0) }
    }
    func start(ip: String, pn: String) {
        stop()
        guard varIPv4(ip), pn.range(of: "^[A-Za-z0-9]+$", options: .regularExpression) != nil else {
            onStatus?("Проверьте IP логгера и номер модуля"); return
        }
        guard schema != nil else { onStatus?("Отсутствует таблица регистров"); return }
        loggerIP = ip; expectedPN = pn
        let run = UUID(); generation = run
        do {
            let listener = try NWListener(using: .tcp, on: NWEndpoint.Port(rawValue: 8899)!)
            self.listener = listener
            listener.stateUpdateHandler = { [weak self] state in
                Task { @MainActor in
                    guard let self, self.generation == run else { return }
                    switch state {
                    case .ready: self.requestCallbacks(run: run)
                    case .failed(let error): self.onStatus?("TCP 8899: \(error.localizedDescription)"); self.stop()
                    default: break
                    }
                }
            }
            listener.newConnectionHandler = { [weak self] client in
                Task { @MainActor in
                    guard let self, self.generation == run, self.connection == nil else { client.cancel(); return }
                    self.connection = client
                    self.callbackTask?.cancel()
                    client.start(queue: self.queue)
                    self.onStatus?("Проверяем модуль…")
                    self.sessionTask = Task { [weak self] in
                        guard let self else { return }
                        do { try await self.session(client) }
                        catch { if self.generation == run { self.onStatus?("\(error.localizedDescription). Нажмите «Подключить» для повтора.") } }
                        client.cancel()
                        if self.generation == run { self.connection = nil }
                    }
                }
            }
            onStatus?("Разрешите доступ к локальной сети")
            listener.start(queue: queue)
        } catch { onStatus?(error.localizedDescription) }
    }
    func stop() {
        generation = UUID()
        callbackTask?.cancel(); sessionTask?.cancel()
        connection?.cancel(); listener?.cancel()
        connection = nil; listener = nil
    }
    private func requestCallbacks(run: UUID) {
        guard let localIP = wifiAddress() else { onStatus?("Подключите iPhone к домашнему Wi‑Fi"); stop(); return }
        onStatus?("Ожидаем логгер → \(localIP):8899")
        callbackTask = Task { [weak self] in
            for _ in 0..<6 {
                guard !Task.isCancelled, let self, self.generation == run, self.connection == nil else { return }
                let udp = NWConnection(host: NWEndpoint.Host(self.loggerIP), port: 58899, using: .udp)
                udp.start(queue: self.queue)
                do { try await withDeadline(udp) { try await send(udp, Data("set>server=\(localIP):8899;".utf8)) } }
                catch { self.onStatus?("UDP: \(error.localizedDescription)") }
                udp.cancel()
                do { try await Task.sleep(nanoseconds: 15_000_000_000) } catch { return }
            }
            if let self, self.connection == nil, self.generation == run {
                self.onStatus?("Логгер не подключился. Закройте Glass Energy на ПК, проверьте Wi‑Fi и повторите.")
                self.stop()
            }
        }
    }
    private func session(_ client: NWConnection) async throws {
        let pn = expectedPN
        let reply = try await withDeadline(client) {
            try await send(client, Data("AT+DTUPN?\r\n".utf8))
            var bytes = Data()
            for _ in 0..<256 {
                bytes += try await receiveExactly(client, 1)
                if bytes.suffix(2) == Data([13,10]) { break }
            }
            return bytes
        }
        guard reply == Data("AT+DTUPN:\(pn)\r\n".utf8) else { throw ProtocolError.invalid("Номер модуля не совпадает") }
        let protocolRaw = try await registers(client, start: 184, count: 1)
        guard protocolRaw[184] == 1 else { throw ProtocolError.invalid("Поддерживается только Protocol 1") }
        guard let schema else { return }
        while !Task.isCancelled {
            let raw = try await registers(client, start: 201, count: 34)
            let snapshot = EnergySnapshot(timestamp: Date(), values: Modbus.values(raw, schema: schema))
            onSnapshot?(estimator.apply(snapshot)); onStatus?("На связи · домашний Wi‑Fi")
            try await Task.sleep(nanoseconds: 5_000_000_000)
        }
    }
}
private func varIPv4(_ value: String) -> Bool {
    var address = in_addr(); return inet_pton(AF_INET, value, &address) == 1
}
private func wifiAddress() -> String? {
    var head: UnsafeMutablePointer<ifaddrs>?
    guard getifaddrs(&head) == 0 else { return nil }
    defer { freeifaddrs(head) }
    var cursor = head
    while let current = cursor {
        let item = current.pointee
        if let address = item.ifa_addr, address.pointee.sa_family == UInt8(AF_INET), String(cString: item.ifa_name) == "en0" {
            var host = [CChar](repeating: 0, count: Int(NI_MAXHOST))
            if getnameinfo(address, socklen_t(address.pointee.sa_len), &host, socklen_t(host.count), nil, 0, NI_NUMERICHOST) == 0 { return String(cString: host) }
        }
        cursor = item.ifa_next
    }
    return nil
}
private func send(_ client: NWConnection, _ data: Data) async throws {
    try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
        client.send(content: data, completion: .contentProcessed { error in
            if let error { continuation.resume(throwing: error) } else { continuation.resume() }
        })
    }
}
private func receiveExactly(_ client: NWConnection, _ count: Int) async throws -> Data {
    var result = Data()
    while result.count < count {
        let remaining = count-result.count
        let part: Data = try await withCheckedThrowingContinuation { continuation in
            client.receive(minimumIncompleteLength: 1, maximumLength: remaining) { data, _, complete, error in
                if let error { continuation.resume(throwing: error) }
                else if let data, !data.isEmpty { continuation.resume(returning: data) }
                else { continuation.resume(throwing: ProtocolError.invalid(complete ? "Логгер закрыл соединение" : "Пустой ответ")) }
            }
        }
        result += part
    }
    return result
}
private func withDeadline<T>(_ client: NWConnection, operation: () async throws -> T) async throws -> T {
    let timer = DispatchWorkItem { client.cancel() }
    DispatchQueue.global().asyncAfter(deadline: .now()+8, execute: timer)
    defer { timer.cancel() }
    return try await operation()
}
private func registers(_ client: NWConnection, start: UInt16, count: UInt16) async throws -> [UInt16: UInt16] {
    try await withDeadline(client) {
        try await send(client, Modbus.request(start: start, count: count))
        let head = try await receiveExactly(client, 3)
        let bytes = [UInt8](head)
        guard bytes[0] == 1, bytes[1] == 3 || bytes[1] == 0x83 else { throw ProtocolError.invalid("Неверный адрес ответа") }
        let length = bytes[1] == 0x83 ? 2 : Int(count)*2+2
        if bytes[1] == 3 && Int(bytes[2]) != Int(count)*2 { throw ProtocolError.invalid("Неверная длина ответа") }
        let tail = try await receiveExactly(client, length)
        return try Modbus.decode(head+tail, start: start, count: count)
    }
}
