import AppKit
import SwiftUI

final class PearLinkAppDelegate: NSObject, NSApplicationDelegate {
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        true
    }
}

@main
struct PearLinkMacApp: App {
    @NSApplicationDelegateAdaptor(PearLinkAppDelegate.self) private var appDelegate
    private var model = AppModel()

    var body: some Scene {
        Window("PearLink", id: "main") {
            RootView(model: model)
                .frame(minWidth: 560, idealWidth: 560, minHeight: 720, idealHeight: 720)
        }
        .defaultSize(width: 560, height: 720)
        .windowStyle(.hiddenTitleBar)
        .commands {
            CommandGroup(replacing: .appSettings) {
                Button("Settings...") {
                    model.navigate(to: .settings)
                }
                .keyboardShortcut(",", modifiers: .command)
            }
            CommandGroup(replacing: .newItem) {}
        }
    }
}
