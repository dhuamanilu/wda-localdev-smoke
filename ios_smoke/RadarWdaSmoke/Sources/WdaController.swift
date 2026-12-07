import Combine
import Foundation
import RadarWdaCore

struct CoreSnapshot: Decodable {
    let state: String
    let error: String?
    let logs: [String]
}

@MainActor
final class WdaController: ObservableObject {
    @Published var state: String = "idle"
    @Published var errorMessage: String?
    @Published var logs: [String] = []
    @Published var uiLogs: [String] = []
    @Published var pairingPath: String = ""
    @Published var runnerBundleID = ""
    @Published var isProbing: Bool = false

    private var timer: Timer?
    private var backgroundBegan: TimeInterval?
    private let backgroundObservationKey = "wda-background-observation-uptime"

    init() {
        loadSavedPairingIfPresent()
        startPolling()
    }

    deinit {
        timer?.invalidate()
    }

    var allLogs: [String] {
        logs + uiLogs
    }

    var isBusyOrRunning: Bool {
        state == "starting" || state == "running"
    }

    private func savedPairingURL() throws -> URL {
        let support = try FileManager.default.url(
            for: .applicationSupportDirectory, in: .userDomainMask,
            appropriateFor: nil, create: true
        )
        var folder = support.appendingPathComponent("LocalPairing", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try folder.setResourceValues(values)
        return folder.appendingPathComponent("pairing.mobiledevicepairing")
    }

    private func loadSavedPairingIfPresent() {
        if let dest = try? savedPairingURL(), FileManager.default.fileExists(atPath: dest.path) {
            pairingPath = dest.path
            appendUiLog("Emparejamiento local disponible.")
        }
    }

    func appendUiLog(_ msg: String) {
        let fmt = DateFormatter()
        fmt.dateFormat = "HH:mm:ss"
        let line = "[\(fmt.string(from: Date())) UI] \(msg)"
        uiLogs.append(line)
        if uiLogs.count > 80 {
            uiLogs.removeFirst(uiLogs.count - 80)
        }
    }

    func importPairingFile(from url: URL) {
        guard !isBusyOrRunning else { return }
        let accessed = url.startAccessingSecurityScopedResource()
        defer {
            if accessed { url.stopAccessingSecurityScopedResource() }
        }
        do {
            let values = try url.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey])
            guard values.isRegularFile == true, let size = values.fileSize, (1...1_048_576).contains(size),
                  url.pathExtension.lowercased() == "mobiledevicepairing" else {
                errorMessage = "Selecciona un archivo .mobiledevicepairing válido."
                return
            }
            let data = try Data(contentsOf: url)
            let dest = try savedPairingURL()
            try data.write(to: dest, options: [.atomic, .completeFileProtection])
            pairingPath = dest.path
            errorMessage = nil
            appendUiLog("Emparejamiento importado al espacio privado de la app.")
        } catch {
            errorMessage = "No se pudo guardar el archivo de emparejamiento."
        }
    }

    func startWda() {
        guard !isBusyOrRunning, !pairingPath.isEmpty else { return }
        errorMessage = nil
        let rc: Int32 = pairingPath.withCString { pPtr in
            runnerBundleID.withCString { bPtr in
                radar_wda_start(pPtr, bPtr, 55)
            }
        }
        if rc != 0 {
            errorMessage = "No se pudo iniciar. Revisa el identificador del runner instalado (\(rc))."
        } else {
            appendUiLog("Arranque WDA solicitado...")
        }
        refreshSnapshot()
    }

    func stopWda() {
        let rc = radar_wda_stop()
        appendUiLog(rc == 0 ? "Señal de parada enviada." : "No había sesión activa para detener.")
        refreshSnapshot()
    }

    func recordBackground() {
        refreshSnapshot()
        guard isBusyOrRunning, backgroundBegan == nil else { return }
        let uptime = ProcessInfo.processInfo.systemUptime
        backgroundBegan = uptime
        UserDefaults.standard.set(uptime, forKey: backgroundObservationKey)
        appendUiLog("app_background wda_state=\(state)")
    }

    func recordForeground() async {
        guard let previous = UserDefaults.standard.object(forKey: backgroundObservationKey) as? Double else {
            return
        }
        UserDefaults.standard.removeObject(forKey: backgroundObservationKey)
        let sameProcess = backgroundBegan != nil
        backgroundBegan = nil
        let seconds = ProcessInfo.processInfo.systemUptime - previous
        let interval = seconds >= 0 ? String(Int(seconds.rounded())) : "unknown"
        refreshSnapshot()
        appendUiLog("app_foreground background_s=\(interval) same_process=\(sameProcess) wda_state=\(state)")
        await probeStatus()
    }

    func probeStatus() async {
        guard !isProbing else { return }
        isProbing = true
        defer { isProbing = false }
        guard let url = URL(string: "http://127.0.0.1:8100/status") else { return }
        let session = URLSession(configuration: .ephemeral, delegate: LocalProbeDelegate(), delegateQueue: nil)
        defer { session.finishTasksAndInvalidate() }
        do {
            var req = URLRequest(url: url)
            req.timeoutInterval = 8
            let (data, resp) = try await session.data(for: req)
            let code = (resp as? HTTPURLResponse)?.statusCode ?? -1
            guard code == 200,
                  let response = try JSONSerialization.jsonObject(with: data) as? [String: Any],
                  let value = response["value"] as? [String: Any],
                  value["ready"] as? Bool == true else {
                appendUiLog("Loopback respondió HTTP \(code), sin confirmar WDA listo.")
                return
            }
            appendUiLog("WDA local confirmado en 127.0.0.1:8100 (HTTP 200, ready=true).")
        } catch let error as URLError {
            appendUiLog("wda_loopback transport_code=\(error.code.rawValue)")
        } catch {
            appendUiLog("wda_loopback invalid_response")
        }
    }

    private func startPolling() {
        timer = Timer.scheduledTimer(withTimeInterval: 0.5, repeats: true) { [weak self] _ in
            Task { @MainActor in
                self?.refreshSnapshot()
            }
        }
    }

    private func refreshSnapshot() {
        guard let rawPtr = radar_wda_snapshot_json() else { return }
        defer { radar_wda_free_string(rawPtr) }
        let jsonString = String(cString: rawPtr)
        guard let data = jsonString.data(using: .utf8),
              let snap = try? JSONDecoder().decode(CoreSnapshot.self, from: data) else {
            return
        }
        state = snap.state
        if let err = snap.error {
            errorMessage = err
        }
        logs = snap.logs
    }
}

private final class LocalProbeDelegate: NSObject, URLSessionTaskDelegate {
    func urlSession(
        _ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void
    ) {
        completionHandler(nil)
    }
}
