import Foundation
import Security
import CryptoKit

// All API connections must be HTTPS and match the exact installer-issued leaf
// certificate fingerprint. Never accept an arbitrary self-signed certificate.
final class PinnedSessionDelegate: NSObject, URLSessionDelegate, URLSessionTaskDelegate {
    let config: CloudConfig
    init(config: CloudConfig) { self.config = config }
    func urlSession(_ session: URLSession, didReceive challenge: URLAuthenticationChallenge,
                    completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        guard challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust,
              let endpoint = URL(string: config.url), challenge.protectionSpace.host == endpoint.host,
              challenge.protectionSpace.port == (endpoint.port ?? 443),
              let trust = challenge.protectionSpace.serverTrust,
              let certificates = SecTrustCopyCertificateChain(trust) as? [SecCertificate], let leaf = certificates.first else {
            completionHandler(.cancelAuthenticationChallenge, nil); return
        }
        let data = SecCertificateCopyData(leaf) as Data
        let digest = SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
        guard digest == config.certificateSHA256 else { completionHandler(.cancelAuthenticationChallenge, nil); return }
        completionHandler(.useCredential, URLCredential(trust: trust))
    }
    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
        completionHandler(nil) // Never forward the bearer token to a redirected host.
    }
}
enum CloudClient {
    private static func request(_ input: CloudConfig, path: String, query: String? = nil, kind: String? = nil) async throws -> Data {
        let config = try input.validated()
        guard var components = URLComponents(string: config.url) else { throw ProtocolError.invalid("Неверный адрес сервера") }
        components.path = path; components.query = query
        guard let endpoint = components.url else { throw ProtocolError.invalid("Неверный адрес сервера") }
        let options = URLSessionConfiguration.ephemeral
        options.timeoutIntervalForRequest = 10; options.timeoutIntervalForResource = 12
        options.urlCache = nil; options.httpCookieStorage = nil; options.httpShouldSetCookies = false
        options.tlsMinimumSupportedProtocolVersion = .TLSv12
        let session = URLSession(configuration: options, delegate: PinnedSessionDelegate(config: config), delegateQueue: nil)
        defer { session.finishTasksAndInvalidate() }
        var request = URLRequest(url: endpoint, cachePolicy: .reloadIgnoringLocalCacheData)
        request.setValue("Bearer \(config.token)", forHTTPHeaderField: "Authorization")
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        if let kind {
            request.httpMethod = "POST"; request.setValue("application/json", forHTTPHeaderField: "Content-Type")
            request.httpBody = try JSONSerialization.data(withJSONObject: ["kind":kind,"confirmed":true])
        }
        let (data, response) = try await session.data(for: request)
        guard let response = response as? HTTPURLResponse, response.statusCode == 200 else {
            throw ProtocolError.invalid((response as? HTTPURLResponse)?.statusCode == 401 ? "Код доступа к серверу не подходит" : "Запрос не принят. Обновите сборщик до 0.2. Для отметки нужны свежие измерения: полный заряд ≥27 В, окончание разряда ≤24 В.")
        }
        guard data.count <= (path == "/v1/history" ? 2_000_000 : 65536) else { throw ProtocolError.invalid("Слишком большой ответ сервера") }
        return data
    }
    static func fetch(_ config: CloudConfig) async throws -> EnergySnapshot? {
        try await JSONDecoder().decode(CloudPayload.self, from: request(config,path:"/v1/snapshot")).snapshot()
    }
    static func history(_ config: CloudConfig) async throws -> ServerHistory {
        try await JSONDecoder().decode(ServerHistory.self, from: request(config,path:"/v1/history",query:"hours=168&points=2800")).validated()
    }
    static func mark(_ config: CloudConfig, kind: String) async throws {
        guard ["full","empty","undo"].contains(kind) else { throw ProtocolError.invalid("Неизвестная отметка") }
        _ = try await request(config,path:"/v1/calibration",kind:kind)
    }
}
