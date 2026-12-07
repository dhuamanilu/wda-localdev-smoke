import Foundation

enum SimulationError: LocalizedError {
    case invalidOrigin
    case transport
    case rejected(Int)
    case unexpectedReply

    var errorDescription: String? {
        switch self {
        case .invalidOrigin: return "Introduce el enlace HTTPS del simulador temporal."
        case .transport: return "El simulador no respondió por HTTPS."
        case .rejected(let code): return "El simulador rechazó el paso (HTTP \(code))."
        case .unexpectedReply: return "La respuesta no coincide con el trabajo simulado."
        }
    }

    var canRetryReceipt: Bool {
        switch self {
        case .transport, .rejected(502), .rejected(503), .rejected(504): return true
        default: return false
        }
    }
}

struct SimulationClient {
    private static let protocolVersion = "radar-ios-simulation-v1"
    private let origin: URL
    private let session: URLSession

    private struct Reply: Decodable {
        let protocolVersion: String
        let probeId: String
        let status: String
        let service: String?
        let jobId: String?
        let account: String?
        let postRef: String?

        enum CodingKeys: String, CodingKey {
            case protocolVersion = "protocol"
            case probeId = "probe_id"
            case status, service
            case jobId = "job_id"
            case account
            case postRef = "post_ref"
        }
    }

    private struct Operation: Encodable {
        let protocolVersion = SimulationClient.protocolVersion
        let probeId: String
        let runId: String
        let operationId = SimulationClient.identifier()
        let kind: String
        let jobId: String?

        enum CodingKeys: String, CodingKey {
            case protocolVersion = "protocol"
            case probeId = "probe_id"
            case runId = "run_id"
            case operationId = "operation_id"
            case kind
            case jobId = "job_id"
        }
    }

    init(origin text: String, session: URLSession? = nil) throws {
        guard let parsed = URLComponents(string: text.trimmingCharacters(in: .whitespacesAndNewlines)),
              parsed.scheme == "https", parsed.port == nil, parsed.user == nil, parsed.password == nil,
              parsed.query == nil, parsed.fragment == nil,
              ["", "/", "/simulation/health"].contains(parsed.path),
              let host = parsed.host?.lowercased(),
              host.range(of: #"^[a-z0-9-]+\.trycloudflare\.com$"#, options: .regularExpression) != nil,
              let origin = URL(string: "https://\(host)") else {
            throw SimulationError.invalidOrigin
        }
        self.origin = origin
        if let session {
            self.session = session
        } else {
            let config = URLSessionConfiguration.ephemeral
            config.httpShouldSetCookies = false
            config.timeoutIntervalForRequest = 8
            config.timeoutIntervalForResource = 12
            self.session = URLSession(configuration: config, delegate: SimulationRedirectGuard(), delegateQueue: nil)
        }
    }

    func run(report: (String) -> Void) async throws {
        defer { session.finishTasksAndInvalidate() }
        let simulator = origin.appendingPathComponent("simulation")
        let hello = try await reply(to: URLRequest(url: simulator.appendingPathComponent("health")))
        guard hello.service == "radar-iphone-simulator", hello.status == "ready",
              hello.probeId.range(of: #"^[a-f0-9]{16}$"#, options: .regularExpression) != nil else {
            throw SimulationError.unexpectedReply
        }
        report("HTTPS confirmado · prueba \(hello.probeId)")
        let runId = Self.identifier()
        func request(_ kind: String, _ jobId: String? = nil) throws -> URLRequest {
            let jobs = simulator.appendingPathComponent("v1").appendingPathComponent("jobs")
            var request = URLRequest(url: jobs)
            request.httpMethod = "POST"
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
            request.httpBody = try JSONEncoder().encode(Operation(
                probeId: hello.probeId, runId: runId, kind: kind, jobId: jobId
            ))
            return request
        }
        let reservation = try await reply(to: request("next"), probeId: hello.probeId)
        guard reservation.status == "reserved", reservation.account == "simulation_account",
              reservation.postRef == "fixture_story", let jobId = reservation.jobId,
              jobId.range(of: #"^[a-f0-9]{32}$"#, options: .regularExpression) != nil else {
            throw SimulationError.unexpectedReply
        }
        report("Trabajo ficticio reservado")
        _ = try await reply(to: request("check", jobId), probeId: hello.probeId, jobId: jobId, status: "allowed")
        report("Reserva verificada")
        _ = try await reply(to: request("publishing", jobId), probeId: hello.probeId, jobId: jobId, status: "allowed")
        report("Permiso simulado concedido")

        let receipt = try request("published", jobId)
        do {
            _ = try await reply(to: receipt, probeId: hello.probeId, jobId: jobId, status: "recorded")
        } catch let error as SimulationError where error.canRetryReceipt && !Task.isCancelled {
            report("Reenviando solo el mismo recibo ficticio")
            _ = try await reply(to: receipt, probeId: hello.probeId, jobId: jobId, status: "recorded")
        }
        report("Recibo ficticio confirmado")
    }

    private static func identifier() -> String {
        UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased()
    }

    private func reply(
        to request: URLRequest, probeId: String? = nil, jobId: String? = nil, status: String? = nil
    ) async throws -> Reply {
        let (data, response): (Data, URLResponse)
        do {
            (data, response) = try await session.data(for: request)
        } catch {
            throw SimulationError.transport
        }
        guard let http = response as? HTTPURLResponse else { throw SimulationError.unexpectedReply }
        guard http.statusCode == 200 else { throw SimulationError.rejected(http.statusCode) }
        guard data.count <= 4096, let reply = try? JSONDecoder().decode(Reply.self, from: data),
              reply.protocolVersion == Self.protocolVersion,
              probeId == nil || reply.probeId == probeId,
              jobId == nil || reply.jobId == jobId,
              status == nil || reply.status == status else {
            throw SimulationError.unexpectedReply
        }
        return reply
    }
}

private final class SimulationRedirectGuard: NSObject, URLSessionTaskDelegate {
    func urlSession(
        _ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void
    ) {
        completionHandler(nil)
    }
}
