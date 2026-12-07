import SwiftUI
import UniformTypeIdentifiers

struct ContentView: View {
    @EnvironmentObject private var controller: WdaController
    @Environment(\.scenePhase) private var scenePhase
    @State private var showImporter = false

    private var statusColor: Color {
        switch controller.state {
        case "running": return .green
        case "starting": return .orange
        case "error": return .red
        default: return .gray
        }
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 14) {
                HStack {
                    Circle()
                        .fill(statusColor)
                        .frame(width: 12, height: 12)
                    Text("Estado: \(controller.state.uppercased())")
                        .font(.headline)
                    Spacer()
                }
                .padding(.horizontal)

                if let err = controller.errorMessage, !err.isEmpty {
                    Text(err)
                        .font(.footnote)
                        .foregroundStyle(.red)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal)
                }

                Form {
                    Section("1. Pairing (una sola vez)") {
                        HStack {
                            Text(controller.pairingPath.isEmpty ? "Sin archivo" : "pairing.mobiledevicepairing OK")
                                .font(.footnote)
                                .foregroundStyle(controller.pairingPath.isEmpty ? Color.secondary : Color.green)
                            Spacer()
                            Button("Importar") {
                                showImporter = true
                            }
                            .disabled(controller.isBusyOrRunning)
                        }
                    }

                    Section("2. Parámetros LocalDevVPN + WDA") {
                        TextField("Runner Bundle ID", text: $controller.runnerBundleID)
                            .autocorrectionDisabled()
                            .textInputAutocapitalization(.never)
                            .font(.footnote)
                            .disabled(controller.isBusyOrRunning)
                        Text("LocalDevVPN · 10.7.0.1")
                            .foregroundStyle(.secondary)
                    }

                    Section("3. Prueba de humo (sin PC)") {
                        if controller.isBusyOrRunning {
                            Button(role: .destructive) {
                                controller.stopWda()
                            } label: {
                                Label("Detener WDA", systemImage: "stop.fill")
                                    .frame(maxWidth: .infinity)
                            }
                        } else {
                            Button {
                                controller.startWda()
                            } label: {
                                Label("Arrancar WDA sin PC", systemImage: "play.fill")
                                    .frame(maxWidth: .infinity)
                            }
                            .buttonStyle(.borderedProminent)
                            .disabled(
                                controller.pairingPath.isEmpty ||
                                controller.runnerBundleID.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                            )
                        }

                        Button {
                            Task { await controller.probeStatus() }
                        } label: {
                            Label("Comprobar WDA local", systemImage: "network")
                        }
                        .disabled(controller.isProbing)
                    }

                    SimulationSection()

                    Section("Logs") {
                        ScrollView {
                            LazyVStack(alignment: .leading, spacing: 4) {
                                ForEach(Array(controller.allLogs.enumerated()), id: \.offset) { _, line in
                                    Text(line)
                                        .font(.system(.caption2, design: .monospaced))
                                        .textSelection(.enabled)
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                }
                            }
                        }
                        .frame(minHeight: 160, maxHeight: 240)
                    }
                }
            }
            .navigationTitle("Radar WDA Smoke")
            .task {
                if scenePhase == .active { await controller.recordForeground() }
            }
            .onChange(of: scenePhase) { phase in
                if phase == .background { controller.recordBackground() }
                if phase == .active { Task { await controller.recordForeground() } }
            }
            .fileImporter(
                isPresented: $showImporter,
                allowedContentTypes: [.data, .item],
                allowsMultipleSelection: false
            ) { result in
                if case .success(let urls) = result, let first = urls.first {
                    controller.importPairingFile(from: first)
                }
            }
        }
    }
}
