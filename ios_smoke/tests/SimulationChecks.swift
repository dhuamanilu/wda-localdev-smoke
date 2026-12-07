import Foundation

private final class FixtureProtocol: URLProtocol {
    static var respond: (URLRequest) throws -> (Int, [String: String]) = { _ in fatalError("missing fixture") }

    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

    override func startLoading() {
        do {
            let (status, fields) = try Self.respond(request)
            let response = HTTPURLResponse(url: request.url!, statusCode: status, httpVersion: nil,
                                           headerFields: ["Content-Type": "application/json"])!
            client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: try JSONSerialization.data(withJSONObject: fields))
            client?.urlProtocolDidFinishLoading(self)
        } catch {
            client?.urlProtocol(self, didFailWithError: error)
        }
    }

    override func stopLoading() {}
}

private func requestBody(_ request: URLRequest) throws -> Data {
    if let data = request.httpBody { return data }
    let stream = request.httpBodyStream!
    stream.open()
    defer { stream.close() }
    var chunk = [UInt8](repeating: 0, count: 512)
    var data = Data()
    while true {
        let count = stream.read(&chunk, maxLength: chunk.count)
        if count == 0 { return data }
        if count < 0 { throw URLError(.cannotDecodeContentData) }
        data.append(contentsOf: chunk.prefix(count))
    }
}

@main
struct SimulationChecks {
    static func main() async throws {
        let origin = "https://fixture.trycloudflare.com"
        for bad in ["http://fixture.trycloudflare.com", "https://fixture.trycloudflare.com.example.org",
                    "https://fixture.trycloudflare.com/v1/ios", "https://user@fixture.trycloudflare.com"] {
            do {
                _ = try SimulationClient(origin: bad)
                fatalError("unsafe origin accepted")
            } catch SimulationError.invalidOrigin {}
        }

        let probe = "0123456789abcdef"
        let job = String(repeating: "a", count: 32)
        for denyPermit in [false, true] {
            var operations: [String] = []
            var receipt: Data?
            var runId: String?
            FixtureProtocol.respond = { request in
                var reply = ["protocol": "radar-ios-simulation-v1", "probe_id": probe]
                if request.httpMethod == "GET" {
                    precondition(request.url?.path == "/simulation/health")
                    reply["status"] = "ready"
                    reply["service"] = "radar-iphone-simulator"
                    return (200, reply)
                }
                precondition(request.httpMethod == "POST" && request.url?.path == "/simulation/v1/jobs")
                let body = try requestBody(request)
                let message = try JSONSerialization.jsonObject(with: body) as! [String: String]
                precondition(message["protocol"] == reply["protocol"] && message["probe_id"] == probe)
                if runId == nil { runId = message["run_id"] }
                precondition(runId != nil && runId == message["run_id"])
                let kind = message["kind"]!
                operations.append(kind)
                reply["job_id"] = job
                if kind == "next" {
                    precondition(message["job_id"] == nil)
                    reply["status"] = "reserved"
                    reply["account"] = "simulation_account"
                    reply["post_ref"] = "fixture_story"
                } else {
                    precondition(message["job_id"] == job)
                    reply["status"] = "allowed"
                }
                if kind == "publishing" && denyPermit { return (409, [:]) }
                if kind == "published" {
                    if let receipt {
                        precondition(receipt == body, "retry must preserve the exact request and operation ID")
                        reply["status"] = "recorded"
                    } else {
                        receipt = body
                        return (503, [:])
                    }
                }
                return (200, reply)
            }
            let config = URLSessionConfiguration.ephemeral
            config.protocolClasses = [FixtureProtocol.self]
            let client = try SimulationClient(origin: origin, session: URLSession(configuration: config))
            do {
                try await client.run { _ in }
                precondition(!denyPermit && operations == ["next", "check", "publishing", "published", "published"])
            } catch SimulationError.rejected(409) {
                precondition(denyPermit && operations == ["next", "check", "publishing"] && receipt == nil)
            }
        }
        print("Simulation checks passed: isolated origin, denied permit, and identical receipt replay.")
    }
}
