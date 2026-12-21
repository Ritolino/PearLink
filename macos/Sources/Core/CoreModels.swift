import Foundation

enum Screen: Equatable, Sendable {
    case home
    case send
    case receive
    case settings
}

enum ThemeChoice: Int, CaseIterable, Identifiable, Sendable {
    case system = 0
    case light = 1
    case dark = 2

    var id: Int { rawValue }

    var label: String {
        switch self {
        case .system: "System"
        case .light: "Light"
        case .dark: "Dark"
        }
    }

    var darkModeValue: Bool? {
        switch self {
        case .system: nil
        case .light: false
        case .dark: true
        }
    }

    static func from(darkMode: Bool?) -> ThemeChoice {
        switch darkMode {
        case nil: .system
        case false: .light
        case true: .dark
        }
    }
}

enum ConnectionModeModel: String, Codable, CaseIterable, Identifiable, Sendable {
    case manual = "manual"
    case selfHosted = "self_hosted"

    var id: String { rawValue }

    var label: String {
        switch self {
        case .manual: "Direct 2-Code"
        case .selfHosted: "Self-Hosted Server"
        }
    }
}

struct AppConfigModel: Codable, Equatable, Sendable {
    var nickname: String
    var downloadDir: String
    var stunEnabled: Bool
    var stunServers: [String]
    var chunkSize: Int
    var darkMode: Bool?
    var connectionMode: ConnectionModeModel
    var serverUrl: String
    var serverToken: String
    var autoAccept: Bool
    var transferLogsEnabled: Bool
    var logDir: String

    enum CodingKeys: String, CodingKey {
        case nickname
        case downloadDir = "download_dir"
        case stunEnabled = "stun_enabled"
        case stunServers = "stun_servers"
        case chunkSize = "chunk_size"
        case darkMode = "dark_mode"
        case connectionMode = "connection_mode"
        case serverUrl = "server_url"
        case serverToken = "server_token"
        case autoAccept = "auto_accept"
        case transferLogsEnabled = "transfer_logs_enabled"
        case logDir = "log_dir"
    }

    init(
        nickname: String,
        downloadDir: String,
        stunEnabled: Bool,
        stunServers: [String],
        chunkSize: Int,
        darkMode: Bool?,
        connectionMode: ConnectionModeModel = .manual,
        serverUrl: String = "",
        serverToken: String = "",
        autoAccept: Bool = false,
        transferLogsEnabled: Bool = false,
        logDir: String = ""
    ) {
        self.nickname = nickname
        self.downloadDir = downloadDir
        self.stunEnabled = stunEnabled
        self.stunServers = stunServers
        self.chunkSize = chunkSize
        self.darkMode = darkMode
        self.connectionMode = connectionMode
        self.serverUrl = serverUrl
        self.serverToken = serverToken
        self.autoAccept = autoAccept
        self.transferLogsEnabled = transferLogsEnabled
        self.logDir = logDir
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.nickname = try c.decodeIfPresent(String.self, forKey: .nickname) ?? ""
        self.downloadDir = try c.decodeIfPresent(String.self, forKey: .downloadDir) ?? ""
        self.stunEnabled = try c.decodeIfPresent(Bool.self, forKey: .stunEnabled) ?? true
        self.stunServers = try c.decodeIfPresent([String].self, forKey: .stunServers) ?? []
        self.chunkSize = try c.decodeIfPresent(Int.self, forKey: .chunkSize) ?? (256 * 1024)
        self.darkMode = try c.decodeIfPresent(Bool.self, forKey: .darkMode)
        self.connectionMode = try c.decodeIfPresent(ConnectionModeModel.self, forKey: .connectionMode) ?? .manual
        self.serverUrl = try c.decodeIfPresent(String.self, forKey: .serverUrl) ?? ""
        self.serverToken = try c.decodeIfPresent(String.self, forKey: .serverToken) ?? ""
        self.autoAccept = try c.decodeIfPresent(Bool.self, forKey: .autoAccept) ?? false
        self.transferLogsEnabled = try c.decodeIfPresent(Bool.self, forKey: .transferLogsEnabled) ?? false
        self.logDir = try c.decodeIfPresent(String.self, forKey: .logDir) ?? ""
    }
}

enum ServerTestState: Equatable, Sendable {
    case idle
    case testing
    case ok(String)
    case err(String)
}

struct ConfigEnvelope: Codable, Sendable {
    let config: AppConfigModel
    let dataDir: String

    enum CodingKeys: String, CodingKey {
        case config
        case dataDir = "data_dir"
    }
}

struct IncomingOfferModel: Equatable, Sendable {
    let sanitizedName: String
    let size: UInt64
    let peerNickname: String
    let resumableOffset: UInt64?
    let sasCode: String
    let connKind: String
}

struct TransferSummaryModel: Equatable, Sendable {
    let bytesTransferred: UInt64
    let bytesSentThisSession: UInt64
    let resumedFrom: UInt64
    let durationSecs: Double
    let avgMbPerSec: Double
    let sha256Hex: String
    let savedPath: String?
}

struct ActiveTransferState: Equatable, Sendable {
    let fileName: String
    let peerNick: String
    let sasCode: String
    let connKind: String
    var done: UInt64
    var total: UInt64
    var lastSampleAt: Date
    var lastSampleBytes: UInt64
    var displaySpeedMb: Double
    var displayEtaSecs: Double
    var baselineInitialized: Bool = false
    let isSender: Bool
    var verifyingDone: UInt64? = nil
    var verifyingTotal: UInt64? = nil
}

enum TransferPhase: Equatable, Sendable {
    case idle
    case preparingCode
    case waitingPeerCode
    case waitingShortCode(code: String, expiresAt: Date)
    case connecting
    case waitingAccept(IncomingOfferModel)
    case transferring(ActiveTransferState)
    case completed(summary: TransferSummaryModel, isSender: Bool)
    case failed(String)
}

enum CoreEvent: Decodable, Sendable {
    case offerReady(code: String)
    case shortCodeReady(code: String, ttlSecs: UInt64)
    case serverTestResult(ok: Bool, message: String)
    case answerCodeReady(code: String)
    case incomingAcceptPrompt(IncomingOfferModel)
    case transferStarted(
        fileName: String,
        peerNick: String,
        sasCode: String,
        connKind: String,
        total: UInt64,
        isSender: Bool
    )
    case verifyProgress(done: UInt64, total: UInt64)
    case progress(done: UInt64, total: UInt64)
    case remotePaused(paused: Bool)
    case finished(summary: TransferSummaryModel, isSender: Bool)
    case error(message: String)

    enum CodingKeys: String, CodingKey {
        case type
        case code
        case ttlSecs = "ttl_secs"
        case ok
        case sanitizedName = "sanitized_name"
        case size
        case peerNickname = "peer_nickname"
        case resumableOffset = "resumable_offset"
        case sasCode = "sas_code"
        case connKind = "conn_kind"
        case fileName = "file_name"
        case peerNick = "peer_nick"
        case total
        case isSender = "is_sender"
        case done
        case paused
        case bytesTransferred = "bytes_transferred"
        case bytesSentThisSession = "bytes_sent_this_session"
        case resumedFrom = "resumed_from"
        case durationSecs = "duration_secs"
        case avgMbPerSec = "avg_mb_per_sec"
        case sha256Hex = "sha256_hex"
        case savedPath = "saved_path"
        case message
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let type = try c.decode(String.self, forKey: .type)
        switch type {
        case "OfferReady":
            self = .offerReady(code: try c.decode(String.self, forKey: .code))
        case "ShortCodeReady":
            self = .shortCodeReady(
                code: try c.decode(String.self, forKey: .code),
                ttlSecs: try c.decode(UInt64.self, forKey: .ttlSecs)
            )
        case "ServerTestResult":
            self = .serverTestResult(
                ok: try c.decode(Bool.self, forKey: .ok),
                message: try c.decode(String.self, forKey: .message)
            )
        case "AnswerCodeReady":
            self = .answerCodeReady(code: try c.decode(String.self, forKey: .code))
        case "IncomingAcceptPrompt":
            self = .incomingAcceptPrompt(
                IncomingOfferModel(
                    sanitizedName: try c.decode(String.self, forKey: .sanitizedName),
                    size: try c.decode(UInt64.self, forKey: .size),
                    peerNickname: try c.decode(String.self, forKey: .peerNickname),
                    resumableOffset: try c.decodeIfPresent(UInt64.self, forKey: .resumableOffset),
                    sasCode: try c.decode(String.self, forKey: .sasCode),
                    connKind: try c.decode(String.self, forKey: .connKind)
                )
            )
        case "TransferStarted":
            self = .transferStarted(
                fileName: try c.decode(String.self, forKey: .fileName),
                peerNick: try c.decode(String.self, forKey: .peerNick),
                sasCode: try c.decode(String.self, forKey: .sasCode),
                connKind: try c.decode(String.self, forKey: .connKind),
                total: try c.decode(UInt64.self, forKey: .total),
                isSender: try c.decode(Bool.self, forKey: .isSender)
            )
        case "VerifyProgress":
            self = .verifyProgress(
                done: try c.decode(UInt64.self, forKey: .done),
                total: try c.decode(UInt64.self, forKey: .total)
            )
        case "Progress":
            self = .progress(
                done: try c.decode(UInt64.self, forKey: .done),
                total: try c.decode(UInt64.self, forKey: .total)
            )
        case "RemotePaused":
            self = .remotePaused(paused: try c.decode(Bool.self, forKey: .paused))
        case "Finished":
            self = .finished(
                summary: TransferSummaryModel(
                    bytesTransferred: try c.decode(UInt64.self, forKey: .bytesTransferred),
                    bytesSentThisSession: try c.decode(UInt64.self, forKey: .bytesSentThisSession),
                    resumedFrom: try c.decode(UInt64.self, forKey: .resumedFrom),
                    durationSecs: try c.decode(Double.self, forKey: .durationSecs),
                    avgMbPerSec: try c.decode(Double.self, forKey: .avgMbPerSec),
                    sha256Hex: try c.decode(String.self, forKey: .sha256Hex),
                    savedPath: try c.decodeIfPresent(String.self, forKey: .savedPath)
                ),
                isSender: try c.decode(Bool.self, forKey: .isSender)
            )
        case "Error":
            self = .error(message: try c.decode(String.self, forKey: .message))
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .type,
                in: c,
                debugDescription: "Unknown CoreEvent type: \(type)"
            )
        }
    }
}

enum UpdateCheckState: Equatable, Sendable {
    case idle
    case checking
    case upToDate(String)
    case available(version: String, url: String)
    case message(String)
}

struct PendingIncomingItem: Codable, Equatable, Sendable, Identifiable {
    let finalPath: String
    let sanitizedName: String
    let downloadedBytes: UInt64
    let totalSize: UInt64
    let modifiedUnix: UInt64

    var id: String { "in:\(finalPath)" }

    enum CodingKeys: String, CodingKey {
        case finalPath = "final_path"
        case sanitizedName = "sanitized_name"
        case downloadedBytes = "downloaded_bytes"
        case totalSize = "total_size"
        case modifiedUnix = "modified_unix"
    }
}

struct InterruptedSendItem: Codable, Equatable, Sendable, Identifiable {
    let filePath: String
    let fileName: String
    let totalSize: UInt64
    let sentBytes: UInt64
    let updatedUnix: UInt64

    var id: String { "out:\(filePath)" }

    enum CodingKeys: String, CodingKey {
        case filePath = "file_path"
        case fileName = "file_name"
        case totalSize = "total_size"
        case sentBytes = "sent_bytes"
        case updatedUnix = "updated_unix"
    }
}

enum InterruptedEntry: Equatable, Sendable, Identifiable {
    case incoming(PendingIncomingItem)
    case outgoing(InterruptedSendItem)

    var id: String {
        switch self {
        case .incoming(let item): item.id
        case .outgoing(let item): item.id
        }
    }

    var timestamp: UInt64 {
        switch self {
        case .incoming(let item): item.modifiedUnix
        case .outgoing(let item): item.updatedUnix
        }
    }
}

struct InterruptedTransfersPayload: Codable, Equatable, Sendable {
    let incoming: [PendingIncomingItem]
    let outgoing: [InterruptedSendItem]

    var isEmpty: Bool {
        incoming.isEmpty && outgoing.isEmpty
    }

    func recentCombined(limit: Int = 3) -> [InterruptedEntry] {
        let all = incoming.map(InterruptedEntry.incoming) + outgoing.map(InterruptedEntry.outgoing)
        return Array(all.sorted { $0.timestamp > $1.timestamp }.prefix(limit))
    }
}

enum Formatters {
    static func bytes(_ b: UInt64) -> String {
        let kb: Double = 1024.0
        let mb: Double = kb * 1024.0
        let gb: Double = mb * 1024.0
        let bf = Double(b)
        if bf >= gb {
            return String(format: "%.2f GB", bf / gb)
        } else if bf >= mb {
            return String(format: "%.2f MB", bf / mb)
        } else if bf >= kb {
            return String(format: "%.1f KB", bf / kb)
        } else {
            return "\(b) B"
        }
    }

    static func eta(_ secs: Double) -> String {
        if secs <= 0.5 {
            return "< 1s"
        }
        let s = UInt64(secs.rounded())
        let m = s / 60
        let h = m / 60
        if h > 0 {
            return String(format: "%dh %02dm", h, m % 60)
        } else if m > 0 {
            return String(format: "%dm %02ds", m, s % 60)
        } else {
            return "\(s)s"
        }
    }
}
