import SwiftUI

struct TransferringView: View {
    @Bindable var model: AppModel
    let state: ActiveTransferState
    @Environment(\.colorScheme) private var scheme

    private var isVerifying: Bool {
        state.verifyingTotal != nil
    }

    private var fraction: Double {
        if let vTotal = state.verifyingTotal {
            guard vTotal > 0 else { return 0 }
            let vDone = state.verifyingDone ?? 0
            return min(max(Double(vDone) / Double(vTotal), 0), 1)
        }
        guard state.total > 0 else { return 0 }
        return min(max(Double(state.done) / Double(state.total), 0), 1)
    }

    private var waitingConfirm: Bool {
        !isVerifying && state.isSender && !state.baselineInitialized
    }

    private var anyPaused: Bool {
        model.isPaused || model.isRemotePaused
    }

    private var statusColor: Color {
        anyPaused ? PeraTheme.warning : PeraTheme.accent(for: scheme)
    }

    private var peerDisplay: String {
        let trimmed = state.peerNick.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? "Anonymous" : trimmed
    }

    private var transferTitle: String {
        if isVerifying {
            return state.isSender ? "Verifying  →  \(peerDisplay)" : "Verifying  ←  \(peerDisplay)"
        } else if waitingConfirm {
            return "Waiting for \(peerDisplay)"
        } else if anyPaused {
            return state.isSender ? "Paused  →  \(peerDisplay)" : "Paused  ←  \(peerDisplay)"
        } else if state.isSender {
            return "Sending  →  \(peerDisplay)"
        } else {
            return "Receiving  ←  \(peerDisplay)"
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .top, spacing: 12) {
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 6) {
                        Circle()
                            .fill(statusColor)
                            .frame(width: 8, height: 8)
                        Text(transferTitle)
                            .font(.headline)
                    }

                    Text(state.fileName)
                        .font(.subheadline.weight(.semibold))
                        .lineLimit(1)
                        .truncationMode(.middle)
                }

                Spacer(minLength: 8)

                if isVerifying {
                Text("Connection: \(state.connKind)  •  SAS: \(state.sasCode)")
                    .font(.caption)
                    .foregroundStyle(.secondary)

                ProgressView(value: fraction)
                    .tint(PeraTheme.accent(for: scheme))

                HStack(alignment: .center, spacing: 12) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Verifying existing data before resume...")
                            .font(.subheadline.weight(.semibold))
                        Text("\(Formatters.bytes(state.verifyingDone ?? 0)) / \(Formatters.bytes(state.verifyingTotal ?? 0))")
                            .font(.caption.monospacedDigit())
                            .foregroundStyle(.secondary)
                    }

                    Spacer(minLength: 8)

                    Button {
                        model.cancelTransfer()
                    } label: {
                        Label("Cancel", systemImage: "xmark")
                    }
                    .buttonStyle(PeraSecondaryButtonStyle(hoverTint: PeraTheme.danger))
                }
                .padding(.top, 2)
            } else if waitingConfirm {
                    Label("SAS: \(state.sasCode)", systemImage: "checkmark.shield.fill")
                        .font(.caption.weight(.bold))
                        .foregroundStyle(PeraTheme.success)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 5)
                        .background(
                            RoundedRectangle(cornerRadius: 8, style: .continuous)
                                .fill(PeraTheme.success.opacity(0.12))
                        )
                } else {
                    Text("\(Int((fraction * 100).rounded()))%")
                        .font(.system(size: 22, weight: .bold).monospacedDigit())
                        .foregroundStyle(statusColor)
                }
            }

            if isVerifying {
                Text("Connection: \(state.connKind)  •  SAS: \(state.sasCode)")
                    .font(.caption)
                    .foregroundStyle(.secondary)

                ProgressView(value: fraction)
                    .tint(PeraTheme.accent(for: scheme))

                HStack(alignment: .center, spacing: 12) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Verifying existing data before resume...")
                            .font(.subheadline.weight(.semibold))
                        Text("\(Formatters.bytes(state.verifyingDone ?? 0)) / \(Formatters.bytes(state.verifyingTotal ?? 0))")
                            .font(.caption.monospacedDigit())
                            .foregroundStyle(.secondary)
                    }

                    Spacer(minLength: 8)

                    Button {
                        model.cancelTransfer()
                    } label: {
                        Label("Cancel", systemImage: "xmark")
                    }
                    .buttonStyle(PeraSecondaryButtonStyle(hoverTint: PeraTheme.danger))
                }
                .padding(.top, 2)
            } else if waitingConfirm {
                Text("Connection: \(state.connKind)")
                    .font(.caption)
                    .foregroundStyle(.secondary)

                HStack(alignment: .center, spacing: 10) {
                    ProgressView()
                        .controlSize(.small)
                    Text("Waiting for the receiver to accept...")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)

                    Spacer(minLength: 8)

                    Button {
                        model.cancelTransfer()
                    } label: {
                        Label("Cancel", systemImage: "xmark")
                    }
                    .buttonStyle(PeraSecondaryButtonStyle(hoverTint: PeraTheme.danger))
                }
                .padding(.top, 2)
            } else {
                Text("Connection: \(state.connKind)  •  SAS: \(state.sasCode)")
                    .font(.caption)
                    .foregroundStyle(.secondary)

                ProgressView(value: fraction)
                    .tint(statusColor)

                HStack(alignment: .center, spacing: 12) {
                    VStack(alignment: .leading, spacing: 2) {
                        if model.isPaused {
                            Text("Paused")
                                .font(.subheadline.weight(.semibold))
                                .foregroundStyle(PeraTheme.warning)
                        } else if model.isRemotePaused {
                            Text("Paused by \(peerDisplay) (only they can resume)")
                                .font(.subheadline.weight(.semibold))
                                .foregroundStyle(PeraTheme.warning)
                        } else {
                            Text(
                                String(
                                    format: "%.2f MB/s  •  ETA %@",
                                    state.displaySpeedMb,
                                    Formatters.eta(state.displayEtaSecs)
                                )
                            )
                            .font(.subheadline.monospacedDigit().weight(.semibold))
                        }

                        Text("\(Formatters.bytes(state.done)) / \(Formatters.bytes(state.total))")
                            .font(.caption.monospacedDigit())
                            .foregroundStyle(.secondary)
                    }

                    Spacer(minLength: 8)

                    HStack(spacing: 8) {
                        Button {
                            model.togglePause()
                        } label: {
                            Label(model.isPaused ? "Resume" : "Pause", systemImage: model.isPaused ? "play.fill" : "pause.fill")
                        }
                        .buttonStyle(PeraSecondaryButtonStyle(hoverTint: PeraTheme.warning))
                        .disabled(model.isRemotePaused && !model.isPaused)

                        Button {
                            model.cancelTransfer()
                        } label: {
                            Label("Cancel", systemImage: "xmark")
                        }
                        .buttonStyle(PeraSecondaryButtonStyle(hoverTint: PeraTheme.danger))
                    }
                }
                .padding(.top, 2)
            }
        }
        .peraGlassCard()
    }
}

struct CompletedView: View {
    @Bindable var model: AppModel
    let summary: TransferSummaryModel
    let isSender: Bool
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Label(
                isSender ? "Transfer sent" : "Received & verified (SHA-256)",
                systemImage: "checkmark.circle.fill"
            )
            .font(.headline)
            .foregroundStyle(PeraTheme.success)

            Text(
                String(
                    format: "Size: %@  •  Duration: %.2f s  •  Avg: %.2f MB/s",
                    Formatters.bytes(summary.bytesTransferred),
                    summary.durationSecs,
                    summary.avgMbPerSec
                )
            )
            .font(.subheadline)

            if summary.resumedFrom > 0 {
                Text("Resumed from: \(Formatters.bytes(summary.resumedFrom))")
                    .font(.subheadline)
            }

            if let path = summary.savedPath {
                Text("Saved to: \(path)")
                    .font(.caption)
                    .textSelection(.enabled)
            }

            Text("SHA-256: \(summary.sha256Hex)")
                .font(.system(.caption2, design: .monospaced))
                .foregroundStyle(.secondary)
                .textSelection(.enabled)

            VStack(spacing: 8) {
                if let path = summary.savedPath {
                    Button {
                        model.revealInFinder(path: path)
                    } label: {
                        Label("Reveal in Finder", systemImage: "folder")
                    }
                    .buttonStyle(PeraSecondaryButtonStyle())
                }

                Button {
                    model.resetSession()
                    model.navigate(to: .home)
                } label: {
                    Text("New transfer")
                        .font(.headline)
                        .frame(maxWidth: .infinity)
                        .frame(height: 32)
                }
                .buttonStyle(PeraPrimaryButtonStyle(tint: PeraTheme.accent(for: scheme)))
            }
            .padding(.top, 4)
        }
        .peraGlassCard()
    }
}

struct FailedView: View {
    @Bindable var model: AppModel
    let message: String
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Label("Transfer failed", systemImage: "exclamationmark.triangle.fill")
                .font(.headline)
                .foregroundStyle(PeraTheme.danger)

            Text(message)
                .font(.subheadline)

            VStack(spacing: 8) {
                if let partialPath = model.failedPartialPath {
                    Button {
                        model.deletePartial(finalPath: partialPath)
                    } label: {
                        Label("Delete partial file", systemImage: "trash")
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(PeraSecondaryButtonStyle(hoverTint: PeraTheme.danger))
                }

                Button {
                    if model.config.connectionMode == .selfHosted {
                        model.navigateHome()
                    } else {
                        model.resetSession()
                    }
                } label: {
                    Text("Go back")
                        .font(.headline)
                        .frame(maxWidth: .infinity)
                        .frame(height: 32)
                }
                .buttonStyle(PeraPrimaryButtonStyle(tint: PeraTheme.accent(for: scheme)))
            }
            .padding(.top, 4)
        }
        .peraGlassCard()
    }
}
