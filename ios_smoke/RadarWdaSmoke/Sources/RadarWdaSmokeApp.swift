import SwiftUI

@main
@MainActor
struct RadarWdaSmokeApp: App {
    @StateObject private var controller = WdaController()

    var body: some Scene {
        WindowGroup {
            ContentView()
                .environmentObject(controller)
        }
    }
}
