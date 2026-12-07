import SwiftUI

struct SimulationSection: View {
    @State private var origin = ""
    @State private var running = false
    @State private var steps: [String] = []
    @State private var error: String?

    var body: some View {
        Section("Simulación HTTPS") {
            TextField("Enlace del simulador", text: $origin)
                .keyboardType(.URL)
                .textContentType(.URL)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .disabled(running)
            Button(running ? "Simulando…" : "Probar reserva y recibo") {
                Task { await simulate() }
            }
            .disabled(running || origin.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            ForEach(steps, id: \.self) { step in Text(step).font(.footnote) }
            if let error {
                Text(error).font(.footnote).foregroundStyle(.red)
            }
        }
    }

    @MainActor
    private func simulate() async {
        guard !running else { return }
        running = true
        steps = []
        error = nil
        defer { running = false }
        do {
            try await SimulationClient(origin: origin).run { steps.append($0) }
        } catch let failure as SimulationError {
            self.error = failure.errorDescription
        } catch {
            self.error = "La simulación se interrumpió."
        }
    }
}
