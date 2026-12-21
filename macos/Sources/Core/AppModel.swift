import AppKit
import Foundation
import Observation
import SwiftUI
import UniformTypeIdentifiers

@MainActor
@Observable
final class AppModel {
    var config: AppConfigModel
    var dataDir: String = ""
    var stunServersText: String = ""

    var screen: Screen = .home
    var phase: TransferPhase = .idle
    var selectedFileURL: URL?
    var offerCodeDisplay: String = ""
    var answerCodeDisplay: String = ""
    var remoteCodeInput: String = ""
    var shortCodeInput: String = ""
    var isPaused: Bool = false
    var isRemotePaused: Bool = false
    var isDropTargeted: Bool = false
    var toastMessage: String?
    var updateState: UpdateCheckState = .idle
    var serverTestState: ServerTestState = .idle
    var interrupted: InterruptedTransfersPayload = InterruptedTransfersPayload(incoming: [], outgoing: [])
    var failedPartialPath: String? = nil

    private var bridge: CoreBridge?
    private var toastTask: Task<Void, Never>?

    var appVersion: String {
        CoreBridge.coreVersion
    }

    var themeChoice: ThemeChoice {
        ThemeChoice.from(darkMode: config.darkMode)
    }

    init() {
        self.config = AppConfigModel(
            nickname: "",
            downloadDir: FileManager.default.homeDirectoryForCurrentUser
                .appendingPathComponent("Downloads").path,
            stunEnabled: true,
            stunServers: ["stun.l.google.com:19302", "stun.cloudflare.com:3478"],
            chunkSize: 256 * 1024,
            darkMode: nil
        )

        let bridge = CoreBridge { [weak self] event in
            Task { @MainActor [weak self] in
                self?.handle(event: event)
            }
        }
        self.bridge = bridge

        if let env = bridge.loadConfig() {
            self.config = env.config
            self.dataDir = env.dataDir
        }
        self.stunServersText = self.config.stunServers.joined(separator: ", ")
        applyAppearance()
        refreshInterrupted()
    }

    func refreshInterrupted() {
        interrupted = bridge?.listInterrupted() ?? InterruptedTransfersPayload(incoming: [], outgoing: [])
    }

    func deletePartial(finalPath: String) {
        if bridge?.deletePartial(finalPath: finalPath) == true {
            if failedPartialPath == finalPath {
                failedPartialPath = nil
            }
            refreshInterrupted()
            showToast("Partial file deleted.")
        } else {
            showToast("Failed to delete partial file.")
        }
    }

    func removeInterruptedSend(filePath: String) {
        if bridge?.removeInterruptedSend(filePath: filePath) == true {
            refreshInterrupted()
            showToast("Removed from list.")
        }
    }

    func resumeInterruptedSend(_ item: InterruptedSendItem) {
        let url = URL(fileURLWithPath: item.filePath)
        guard FileManager.default.fileExists(atPath: url.path) else {
            showToast("Original file not found.")
            return
        }
        resetSession()
        selectFile(url)
        if config.connectionMode == .selfHosted {
            startServerSend()
        } else {
            navigate(to: .send)
            startGenerateOffer()
        }
    }

    func applyAppearance() {
        let appearance: NSAppearance? = switch config.darkMode {
        case nil: nil
        case false: NSAppearance(named: .aqua)
        case true: NSAppearance(named: .darkAqua)
        }
        NSApp?.appearance = appearance
        for window in NSApp?.windows ?? [] {
            window.appearance = appearance
        }
    }

    func saveConfig() {
        bridge?.saveConfig(config)
    }

    func setTheme(_ choice: ThemeChoice) {
        config.darkMode = choice.darkModeValue
        applyAppearance()
        saveConfig()
    }

    func commitStunServers() {
        let parsed = stunServersText
            .split(separator: ",")
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
        if !parsed.isEmpty {
            config.stunServers = parsed
            saveConfig()
        }
    }

    func showToast(_ message: String) {
        toastMessage = message
        toastTask?.cancel()
        toastTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(3.5))
            guard !Task.isCancelled else { return }
            withAnimation(PeraTheme.spring) {
                self?.toastMessage = nil
            }
        }
    }

    func navigateHome() {
        let busy: Bool = switch phase {
        case .transferring: true
        default: false
        }
        if !busy {
            resetSession()
            refreshInterrupted()
        }
        withAnimation(PeraTheme.spring) {
            screen = .home
        }
    }

    func navigate(to target: Screen) {
        withAnimation(PeraTheme.spring) {
            screen = target
        }
    }

    func resetSession() {
        bridge?.reset()
        offerCodeDisplay = ""
        answerCodeDisplay = ""
        remoteCodeInput = ""
        shortCodeInput = ""
        isPaused = false
        isRemotePaused = false
        failedPartialPath = nil
        withAnimation(PeraTheme.spring) {
            phase = .idle
        }
    }

    func selectFile(_ url: URL) {
        var isDir: ObjCBool = false
        guard FileManager.default.fileExists(atPath: url.path, isDirectory: &isDir), !isDir.boolValue else {
            showToast("Please choose a file, not a folder.")
            return
        }
        selectedFileURL = url
    }

    func pickFileFromPanel() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        panel.prompt = "Choose"
        if panel.runModal() == .OK, let url = panel.url {
            resetSession()
            selectFile(url)
            if config.connectionMode == .selfHosted {
                startServerSend()
            } else {
                navigate(to: .send)
            }
        }
    }

    func pickFileInSendScreen() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        panel.prompt = "Choose"
        if panel.runModal() == .OK, let url = panel.url {
            selectFile(url)
        }
    }

    func pickDownloadFolder() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.canCreateDirectories = true
        panel.allowsMultipleSelection = false
        panel.prompt = "Select Folder"
        let currentURL = URL(fileURLWithPath: config.downloadDir)
        if FileManager.default.fileExists(atPath: currentURL.path) {
            panel.directoryURL = currentURL
        } else {
            panel.directoryURL = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Downloads")
        }
        if panel.runModal() == .OK, let url = panel.url {
            config.downloadDir = url.path
            saveConfig()
            refreshInterrupted()
            showToast("Downloads folder updated.")
        }
    }

    func pickLogFolder() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.canCreateDirectories = true
        panel.allowsMultipleSelection = false
        panel.prompt = "Select Folder"
        if !config.logDir.isEmpty {
            let currentURL = URL(fileURLWithPath: config.logDir)
            if FileManager.default.fileExists(atPath: currentURL.path) {
                panel.directoryURL = currentURL
            }
        }
        if panel.runModal() == .OK, let url = panel.url {
            config.logDir = url.path
            saveConfig()
            showToast("Log folder updated.")
        }
    }

    func openLogFolder() {
        guard !config.logDir.isEmpty else { return }
        let url = URL(fileURLWithPath: config.logDir)
        try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        NSWorkspace.shared.open(url)
    }

    func startGenerateOffer() {
        resetSession()
        withAnimation(PeraTheme.spring) {
            phase = .preparingCode
        }
        bridge?.startOffer()
    }

    func startConnectSender() {
        guard let fileURL = selectedFileURL else { return }
        let answer = remoteCodeInput.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !answer.isEmpty else { return }
        remoteCodeInput = answer
        withAnimation(PeraTheme.spring) {
            phase = .connecting
        }
        bridge?.connectSender(filePath: fileURL.path, answerCode: answer)
    }

    func startGenerateAnswer() {
        let offer = remoteCodeInput.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !offer.isEmpty else { return }
        resetSession()
        remoteCodeInput = offer
        withAnimation(PeraTheme.spring) {
            phase = .preparingCode
        }
        bridge?.startReceive(offerCode: offer)
    }

    func testServerConnection() {
        guard serverTestState != .testing else { return }
        serverTestState = .testing
        bridge?.testServer(url: config.serverUrl, token: config.serverToken)
    }

    func startServerSend() {
        guard let fileURL = selectedFileURL else { return }
        resetSession()
        withAnimation(PeraTheme.spring) {
            phase = .preparingCode
            screen = .send
        }
        bridge?.startServerSend(filePath: fileURL.path)
    }

    func startServerReceive() {
        let code = shortCodeInput.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !code.isEmpty else { return }
        resetSession()
        withAnimation(PeraTheme.spring) {
            phase = .connecting
            screen = .receive
        }
        bridge?.startServerReceive(shortCode: code)
    }

    func respondIncoming(accept: Bool) {
        bridge?.respondIncoming(accept: accept)
    }

    func togglePause() {
        if isPaused {
            isPaused = false
            if case .transferring(var state) = phase {
                state.lastSampleAt = Date()
                state.lastSampleBytes = state.done
                phase = .transferring(state)
            }
            bridge?.resume()
        } else {
            isPaused = true
            bridge?.pause()
        }
    }

    func cancelTransfer() {
        isPaused = false
        bridge?.cancel()
    }

    func copyToClipboard(_ text: String, toast: String) {
        let pb = NSPasteboard.general
        pb.clearContents()
        pb.setString(text, forType: .string)
        showToast(toast)
    }

    func pasteRemoteCodeFromClipboard() {
        if let text = NSPasteboard.general.string(forType: .string) {
            remoteCodeInput = text.trimmingCharacters(in: .whitespacesAndNewlines)
        }
    }

    func revealInFinder(path: String) {
        let url = URL(fileURLWithPath: path)
        if FileManager.default.fileExists(atPath: url.path) {
            NSWorkspace.shared.activateFileViewerSelecting([url])
        } else {
            let parent = url.deletingLastPathComponent()
            NSWorkspace.shared.open(parent)
        }
    }

    func exportDiagnostics() {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "pearlink-diagnostics.txt"
        panel.allowedContentTypes = [.plainText]
        if panel.runModal() == .OK, let url = panel.url {
            let text = bridge?.exportDiagnostics() ?? ""
            do {
                try text.write(to: url, atomically: true, encoding: .utf8)
                showToast("Diagnostics log saved.")
            } catch {
                showToast("Failed to save diagnostics log.")
            }
        }
    }

    func checkForUpdates() {
        guard updateState != .checking else { return }
        updateState = .checking
        let version = appVersion
        Task { [weak self] in
            let result = await UpdateChecker.checkLatestRelease(currentVersion: version)
            guard let self else { return }
            withAnimation(PeraTheme.spring) {
                self.updateState = result
            }
        }
    }

    private func handle(event: CoreEvent) {
        switch event {
        case .offerReady(let code):
            offerCodeDisplay = code
            copyToClipboard(code, toast: "Connection code copied to clipboard.")
            withAnimation(PeraTheme.spring) {
                phase = .waitingPeerCode
            }

        case .shortCodeReady(let code, let ttlSecs):
            copyToClipboard(code, toast: "6-digit code copied to clipboard.")
            withAnimation(PeraTheme.spring) {
                phase = .waitingShortCode(
                    code: code,
                    expiresAt: Date().addingTimeInterval(TimeInterval(ttlSecs))
                )
            }

        case .serverTestResult(let ok, let message):
            withAnimation(PeraTheme.spring) {
                serverTestState = ok ? .ok(message) : .err(message)
            }

        case .answerCodeReady(let code):
            answerCodeDisplay = code
            copyToClipboard(code, toast: "Response code copied to clipboard.")
            withAnimation(PeraTheme.spring) {
                phase = .waitingPeerCode
            }

        case .incomingAcceptPrompt(let offer):
            withAnimation(PeraTheme.spring) {
                phase = .waitingAccept(offer)
            }

        case .transferStarted(let fileName, let peerNick, let sasCode, let connKind, let total, let isSender):
            isPaused = false
            isRemotePaused = false
            offerCodeDisplay = ""
            answerCodeDisplay = ""
            remoteCodeInput = ""
            shortCodeInput = ""
            withAnimation(PeraTheme.spring) {
                phase = .transferring(
                    ActiveTransferState(
                        fileName: fileName,
                        peerNick: peerNick,
                        sasCode: sasCode,
                        connKind: connKind,
                        done: 0,
                        total: total,
                        lastSampleAt: Date(),
                        lastSampleBytes: 0,
                        displaySpeedMb: 0.0,
                        displayEtaSecs: 0.0,
                        isSender: isSender
                    )
                )
            }

        case .verifyProgress(let done, let total):
            guard case .transferring(var state) = phase else { return }
            state.verifyingDone = done
            state.verifyingTotal = total
            phase = .transferring(state)

        case .progress(let done, let total):
            guard case .transferring(var state) = phase else { return }
            state.verifyingDone = nil
            state.verifyingTotal = nil
            state.done = done
            state.total = total
            let now = Date()
            if !state.baselineInitialized {
                state.baselineInitialized = true
                if done > 512 * 1024 {
                    state.lastSampleAt = now
                    state.lastSampleBytes = done
                    state.displaySpeedMb = 0.0
                    state.displayEtaSecs = 0.0
                    phase = .transferring(state)
                    return
                }
            }
            if isPaused || isRemotePaused {
                state.lastSampleAt = now
                state.lastSampleBytes = done
            } else {
                let elapsed = now.timeIntervalSince(state.lastSampleAt)
                if elapsed >= 0.5 {
                    let delta = Double(done >= state.lastSampleBytes ? done - state.lastSampleBytes : 0)
                    let instMb = (delta / (1024.0 * 1024.0)) / elapsed
                    state.displaySpeedMb = state.displaySpeedMb > 0.01
                        ? (0.35 * instMb + 0.65 * state.displaySpeedMb)
                        : instMb
                    state.displayEtaSecs = (state.displaySpeedMb > 0.01 && total > done)
                        ? (Double(total - done) / (1024.0 * 1024.0)) / state.displaySpeedMb
                        : 0.0
                    state.lastSampleAt = now
                    state.lastSampleBytes = done
                }
            }
            phase = .transferring(state)

        case .remotePaused(let paused):
            isRemotePaused = paused
            if !paused, case .transferring(var state) = phase {
                state.lastSampleAt = Date()
                state.lastSampleBytes = state.done
                phase = .transferring(state)
            }

        case .finished(let summary, let isSender):
            isPaused = false
            isRemotePaused = false
            failedPartialPath = nil
            offerCodeDisplay = ""
            answerCodeDisplay = ""
            remoteCodeInput = ""
            shortCodeInput = ""
            refreshInterrupted()
            withAnimation(PeraTheme.spring) {
                phase = .completed(summary: summary, isSender: isSender)
            }

        case .error(let message):
            isPaused = false
            isRemotePaused = false
            let activeReceiveName: String? = if case .transferring(let st) = phase, !st.isSender {
                st.fileName
            } else {
                nil
            }
            refreshInterrupted()
            if let name = activeReceiveName {
                failedPartialPath = interrupted.incoming.first(where: { $0.sanitizedName == name })?.finalPath
            } else {
                failedPartialPath = nil
            }
            withAnimation(PeraTheme.spring) {
                phase = .failed(message)
            }
        }
    }
}
