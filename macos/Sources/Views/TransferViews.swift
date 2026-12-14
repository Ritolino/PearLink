import SwiftUI

struct TransferringView: View {
    @Bindable var model: AppModel
    let state: ActiveTransferState
    @Environment(\.colorScheme) private var scheme

    private var fraction: Double {
        guard state.total > 0 else { return 0 }
        return min(max(Double(state.done) / Double(state.total), 0), 1)
    }

    private var waitingConfirm: Bool {
        state.isSender && !state.baselineInitialized
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(waitingConfirm
                 ? "Waiting for receiver confirmation"
                 : (model.isPaused ? "Paused" : (state.isSender ? "Sending" : "Receiving")))
                .font(.headline)

            Text(state.fileName)
                .font(.subheadline.weight(.semibold))
                .lineLimit(1)
                .truncationMode(.middle)

            if !state.peerNick.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                Text("Peer: \(state.peerNick)")
                    .font(.subheadline)
            }

            if waitingConfirm {
                Text("Connection: \(state.connKind)")
                    .font(.caption)
                    .foregroundStyle(.secondary)

                Label("Verification code (SAS): \(state.sasCode)", systemImage: "checkmark.shield.fill")
                    .font(.subheadline.weight(.bold))
                    .foregroundStyle(PeraTheme.success)

                HStack(spacing: 10) {
                    ProgressView()
                        .controlSize(.small)
                    Text("Waiting for the receiver to accept the transfer...")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                }
                .padding(.top, 4)

                HStack(spacing: 10) {
                    Button {
                        model.cancelTransfer()
                    } label: {
                        Label("Cancel", systemImage: "xmark")
                    }
                    .buttonStyle(PeraSecondaryButtonStyle(hoverTint: PeraTheme.danger))
                }
                .padding(.top, 4)
            } else {
                Text("Connection: \(state.connKind)  •  SAS: \(state.sasCode)")
                    .font(.caption)
                    .foregroundStyle(.secondary)

                HStack(spacing: 10) {
                    Text("\(Int((fraction * 100).rounded()))%")
                        .font(.subheadline.monospacedDigit().weight(.bold))
                        .frame(width: 44, alignment: .leading)

                    ProgressView(value: fraction)
                        .tint(PeraTheme.accent(for: scheme))
                }

                if model.isPaused {
                    Text("\(Formatters.bytes(state.done)) / \(Formatters.bytes(state.total))  •  Paused")
                        .font(.subheadline.monospacedDigit())
                } else {
                    Text(
                        String(
                            format: "%@ / %@  •  %.2f MB/s  •  ETA %@",
                            Formatters.bytes(state.done),
                            Formatters.bytes(state.total),
                            state.displaySpeedMb,
                            Formatters.eta(state.displayEtaSecs)
                        )
                    )
                    .font(.subheadline.monospacedDigit())
                }

                HStack(spacing: 10) {
                    Button {
                        model.togglePause()
                    } label: {
                        Label(model.isPaused ? "Resume" : "Pause", systemImage: model.isPaused ? "play.fill" : "pause.fill")
                    }
                    .buttonStyle(PeraSecondaryButtonStyle(hoverTint: PeraTheme.warning))

                    Button {
                        model.cancelTransfer()
                    } label: {
                        Label("Cancel", systemImage: "xmark")
                    }
                    .buttonStyle(PeraSecondaryButtonStyle(hoverTint: PeraTheme.danger))
                }
                .padding(.top, 4)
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

            Button {
                model.resetSession()
            } label: {
                Text("Go back")
                    .font(.headline)
                    .frame(maxWidth: .infinity)
                    .frame(height: 32)
            }
            .buttonStyle(PeraPrimaryButtonStyle(tint: PeraTheme.accent(for: scheme)))
            .padding(.top, 4)
        }
        .peraGlassCard()
    }
}
