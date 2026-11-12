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
    static func fetch(_ input: CloudConfig) async throws -> EnergySnapshot? {
        let config = try input.validated()
        guard let endpoint = URL(string: config.url) else { throw ProtocolError.invalid("Неверный адрес сервера") }
        let options = URLSessionConfiguration.ephemeral
        options.timeoutIntervalForRequest = 10; options.timeoutIntervalForResource = 12
        options.urlCache = nil; options.httpCookieStorage = nil; options.httpShouldSetCookies = false
        options.tlsMinimumSupportedProtocolVersion = .TLSv12
        let session = URLSession(configuration: options, delegate: PinnedSessionDelegate(config: config), delegateQueue: nil)
        defer { session.finishTasksAndInvalidate() }
        var request = URLRequest(url: endpoint, cachePolicy: .reloadIgnoringLocalCacheData)
        request.setValue("Bearer \(config.token)", forHTTPHeaderField: "Authorization")
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        let (data, response) = try await session.data(for: request)
        guard let response = response as? HTTPURLResponse, response.statusCode == 200 else {
            throw ProtocolError.invalid((response as? HTTPURLResponse)?.statusCode == 401 ? "Код доступа к серверу не подходит" : "Сервер не отдал показания")
        }
        guard data.count <= 65536 else { throw ProtocolError.invalid("Слишком большой ответ сервера") }
        return try JSONDecoder().decode(CloudPayload.self, from: data).snapshot()
    }
}
