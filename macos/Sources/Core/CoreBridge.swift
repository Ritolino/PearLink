import Foundation
import PearLinkCore

private final class CallbackBox: @unchecked Sendable {
    let handler: @Sendable (CoreEvent) -> Void

    init(_ handler: @escaping @Sendable (CoreEvent) -> Void) {
        self.handler = handler
    }
}

private let cEventTrampoline: PearLinkEventCallback = { ctx, rawJson in
    guard let ctx, let rawJson else { return }
    let box = Unmanaged<CallbackBox>.fromOpaque(ctx).takeUnretainedValue()
    let data = Data(bytes: rawJson, count: strlen(rawJson))
    guard let event = try? JSONDecoder().decode(CoreEvent.self, from: data) else { return }
    box.handler(event)
}

final class CoreBridge: @unchecked Sendable {
    private var handle: OpaquePointer?
    private let callbackBox: CallbackBox
    private let callbackPtr: UnsafeMutableRawPointer

    init(onEvent: @escaping @Sendable (CoreEvent) -> Void) {
        let box = CallbackBox(onEvent)
        self.callbackBox = box
        self.callbackPtr = Unmanaged.passRetained(box).toOpaque()
        self.handle = pearlink_core_new(cEventTrampoline, callbackPtr)
    }

    deinit {
        if let handle {
            pearlink_core_free(handle)
        }
        Unmanaged<CallbackBox>.fromOpaque(callbackPtr).release()
    }

    static var coreVersion: String {
        guard let ptr = pearlink_core_version() else { return "1.0.0" }
        return String(cString: ptr)
    }

    func loadConfig() -> ConfigEnvelope? {
        guard let handle, let raw = pearlink_core_get_config_json(handle) else { return nil }
        defer { pearlink_string_free(raw) }
        let data = Data(bytes: raw, count: strlen(raw))
        return try? JSONDecoder().decode(ConfigEnvelope.self, from: data)
    }

    @discardableResult
    func saveConfig(_ config: AppConfigModel) -> Bool {
        guard let handle,
              let data = try? JSONEncoder().encode(config),
              let json = String(data: data, encoding: .utf8)
        else { return false }
        return json.withCString { cStr in
            pearlink_core_save_config_json(handle, cStr)
        }
    }

    func startOffer() {
        guard let handle else { return }
        pearlink_core_start_offer(handle)
    }

    func connectSender(filePath: String, answerCode: String) {
        guard let handle else { return }
        filePath.withCString { fPtr in
            answerCode.withCString { aPtr in
                pearlink_core_connect_sender(handle, fPtr, aPtr)
            }
        }
    }

    func startReceive(offerCode: String) {
        guard let handle else { return }
        offerCode.withCString { oPtr in
            pearlink_core_start_receive(handle, oPtr)
        }
    }

    func testServer(url: String, token: String) {
        guard let handle else { return }
        url.withCString { uPtr in
            token.withCString { tPtr in
                pearlink_core_test_server(handle, uPtr, tPtr)
            }
        }
    }

    func startServerSend(filePath: String) {
        guard let handle else { return }
        filePath.withCString { fPtr in
            pearlink_core_start_server_send(handle, fPtr)
        }
    }

    func startServerReceive(shortCode: String) {
        guard let handle else { return }
        shortCode.withCString { cPtr in
            pearlink_core_start_server_receive(handle, cPtr)
        }
    }

    func respondIncoming(accept: Bool) {
        guard let handle else { return }
        pearlink_core_respond_incoming(handle, accept)
    }

    func pause() {
        guard let handle else { return }
        pearlink_core_pause(handle)
    }

    func resume() {
        guard let handle else { return }
        pearlink_core_resume(handle)
    }

    func cancel() {
        guard let handle else { return }
        pearlink_core_cancel(handle)
    }

    func reset() {
        guard let handle else { return }
        pearlink_core_reset(handle)
    }

    func exportDiagnostics() -> String {
        guard let handle, let raw = pearlink_core_export_diagnostics(handle) else { return "" }
        defer { pearlink_string_free(raw) }
        return String(cString: raw)
    }

    func listInterrupted() -> InterruptedTransfersPayload {
        guard let handle, let raw = pearlink_core_list_interrupted_json(handle) else {
            return InterruptedTransfersPayload(incoming: [], outgoing: [])
        }
        defer { pearlink_string_free(raw) }
        let data = Data(bytes: raw, count: strlen(raw))
        return (try? JSONDecoder().decode(InterruptedTransfersPayload.self, from: data))
            ?? InterruptedTransfersPayload(incoming: [], outgoing: [])
    }

    @discardableResult
    func deletePartial(finalPath: String) -> Bool {
        guard let handle else { return false }
        return finalPath.withCString { ptr in
            pearlink_core_delete_partial(handle, ptr)
        }
    }

    @discardableResult
    func removeInterruptedSend(filePath: String) -> Bool {
        guard let handle else { return false }
        return filePath.withCString { ptr in
            pearlink_core_remove_interrupted_send(handle, ptr)
        }
    }
}
