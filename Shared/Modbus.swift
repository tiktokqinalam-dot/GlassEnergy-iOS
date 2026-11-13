import Foundation

enum ProtocolError: LocalizedError {
    case invalid(String)
    var errorDescription: String? { if case .invalid(let text) = self { return text }; return nil }
}
enum Modbus {
    static func crc(_ bytes: [UInt8]) -> UInt16 {
        var result: UInt16 = 0xffff
        for byte in bytes {
            result ^= UInt16(byte)
            for _ in 0..<8 { result = (result >> 1) ^ (result & 1 != 0 ? 0xa001 : 0) }
        }
        return result
    }
    static func request(start: UInt16, count: UInt16) -> Data {
        var bytes: [UInt8] = [1,3,UInt8(start >> 8),UInt8(start & 255),UInt8(count >> 8),UInt8(count & 255)]
        let checksum = crc(bytes); bytes += [UInt8(checksum & 255),UInt8(checksum >> 8)]
        return Data(bytes)
    }
    static func decode(_ frame: Data, start: UInt16, count: UInt16) throws -> [UInt16: UInt16] {
        let bytes = [UInt8](frame)
        guard bytes.count >= 5, crc(bytes) == 0 else { throw ProtocolError.invalid("Ошибка CRC ответа") }
        if bytes[0] == 1 && bytes[1] == 0x83 { throw ProtocolError.invalid("Исключение Modbus: \(bytes[2])") }
        guard bytes.count == Int(count)*2+5, bytes[0] == 1, bytes[1] == 3, Int(bytes[2]) == Int(count)*2 else {
            throw ProtocolError.invalid("Неожиданный ответ Modbus")
        }
        var registers: [UInt16: UInt16] = [:]
        for offset in 0..<Int(count) {
            let index = 3 + offset * 2
            let high = UInt16(bytes[index]) << 8
            let low = UInt16(bytes[index + 1])
            registers[start + UInt16(offset)] = high | low
        }
        return registers
    }
    struct Field: Decodable {
        var key: String; var register: UInt16; var divisor: Double?; var signed: Bool?; var word_count: Int?
    }
    struct Schema: Decodable { var live: [Field] }
    static func values(_ raw: [UInt16: UInt16], schema: Schema) -> [String: Double] {
        var result: [String: Double] = [:]
        for field in schema.live {
            guard let first = raw[field.register] else { continue }
            var number = Double(first)
            if field.word_count == 2 {
                guard let second = raw[field.register+1] else { continue }
                number = Double(UInt32(first)<<16 | UInt32(second))
            } else if field.signed == true { number = Double(Int16(bitPattern: first)) }
            result[field.key] = number / (field.divisor ?? 1)
        }
        return result
    }
}
