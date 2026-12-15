import SwiftUI

struct SendView: View {
    @Bindable var model: AppModel
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Send a file")
                .font(.title2.weight(.bold))

            switch model.phase {
            case .idle, .preparingCode, .waitingPeerCode, .waitingShortCode:
                filePickerSection
                stepSection

            case .connecting:
                VStack(alignment: .leading, spacing: 12) {
                    HStack(spacing: 10) {
                        ProgressView()
                            .controlSize(.small)
                        Text("Establishing direct connection...")
                            .font(.subheadline.weight(.semibold))
                    }
                    Button("Cancel") {
                        model.resetSession()
                    }
                    .buttonStyle(PeraSecondaryButtonStyle())
                }
                .peraGlassCard()

            case .transferring(let state):
                TransferringView(model: model, state: state)

            case .completed(let summary, let isSender):
                CompletedView(model: model, summary: summary, isSender: isSender)

            case .failed(let err):
                FailedView(model: model, message: err)

            case .waitingAccept:
                EmptyView()
            }
        }
    }

    private var filePickerSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("File to send")
                .peraSectionLabel()

            HStack(spacing: 10) {
                Button("Choose file...") {
                    model.pickFileInSendScreen()
                }
                .buttonStyle(PeraSecondaryButtonStyle())

                if let url = model.selectedFileURL {
                    let size = (try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0
                    Text("\(url.lastPathComponent) (\(Formatters.bytes(UInt64(max(0, size)))))")
                        .font(.subheadline.weight(.semibold))
                        .lineLimit(1)
                        .truncationMode(.middle)
                } else {
                    Text("No file selected (you can also drag & drop it here)")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                }
            }
            .peraGlassCard()
        }
    }

    @ViewBuilder
    private var stepSection: some View {
        switch model.phase {
        case .idle:
            Button {
                if model.config.connectionMode == .selfHosted {
                    model.startServerSend()
                } else {
                    model.startGenerateOffer()
                }
            } label: {
                Text(model.config.connectionMode == .selfHosted ? "Generate 6-digit code" : "1. Create connection code")
                    .font(.headline)
                    .frame(maxWidth: .infinity)
                    .frame(height: 32)
            }
            .buttonStyle(PeraPrimaryButtonStyle(tint: PeraTheme.accent(for: scheme)))
            .disabled(model.selectedFileURL == nil)

        case .waitingShortCode(let code, let expiresAt):
            VStack(alignment: .leading, spacing: 10) {
                Text("Share this 6-digit code with the receiver")
                    .peraSectionLabel()

                Text(code)
                    .font(.system(size: 32, weight: .bold, design: .monospaced))
                    .foregroundStyle(PeraTheme.accent(for: scheme))
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .center)
                    .padding(.vertical, 8)

                TimelineView(.periodic(from: .now, by: 1)) { ctx in
                    let rem = max(0, Int(expiresAt.timeIntervalSince(ctx.date)))
                    HStack(spacing: 8) {
                        Button {
                            model.copyToClipboard(code, toast: "6-digit code copied to clipboard.")
                        } label: {
                            Label("Copy code", systemImage: "doc.on.doc")
                        }
                        .buttonStyle(PeraSecondaryButtonStyle())

                        ProgressView()
                            .controlSize(.small)

                        Text(String(format: "Waiting • %dm %02ds", rem / 60, rem % 60))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }

                Button("Cancel") {
                    model.resetSession()
                }
                .buttonStyle(PeraSecondaryButtonStyle())
            }
            .peraGlassCard()

        case .preparingCode:
            HStack(spacing: 10) {
                ProgressView()
                    .controlSize(.small)
                Text("Preparing connection code...")
                    .font(.subheadline)
            }
            .peraGlassCard()

        case .waitingPeerCode:
            VStack(alignment: .leading, spacing: 8) {
                Text("1. Send this code to the receiver")
                    .peraSectionLabel()

                Text(model.offerCodeDisplay)
                    .font(.system(.callout, design: .monospaced))
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(10)
                    .background(.quaternary.opacity(0.4), in: RoundedRectangle(cornerRadius: 10, style: .continuous))

                HStack(spacing: 8) {
                    Button {
                        model.copyToClipboard(model.offerCodeDisplay, toast: "Connection code copied to clipboard.")
                    } label: {
                        Label("Copy code", systemImage: "doc.on.doc")
                    }
                    .buttonStyle(PeraSecondaryButtonStyle())

                    Button {
                        model.startGenerateOffer()
                    } label: {
                        Label("Regenerate", systemImage: "arrow.clockwise")
                    }
                    .buttonStyle(PeraSecondaryButtonStyle())
                }
            }
            .peraGlassCard()

            VStack(alignment: .leading, spacing: 8) {
                Text("2. Paste the response code received")
                    .peraSectionLabel()

                TextEditor(text: $model.remoteCodeInput)
                    .font(.system(.callout, design: .monospaced))
                    .frame(height: 72)
                    .scrollContentBackground(.hidden)
                    .padding(8)
                    .background(.quaternary.opacity(0.4), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                    .overlay(alignment: .topLeading) {
                        if model.remoteCodeInput.isEmpty {
                            Text("DLA1-...")
                                .font(.system(.callout, design: .monospaced))
                                .foregroundStyle(.tertiary)
                                .padding(.horizontal, 13)
                                .padding(.vertical, 10)
                                .allowsHitTesting(false)
                        }
                    }

                HStack(spacing: 8) {
                    Button {
                        model.pasteRemoteCodeFromClipboard()
                    } label: {
                        Label("Paste from clipboard", systemImage: "doc.on.clipboard")
                    }
                    .buttonStyle(PeraSecondaryButtonStyle())
                }

                let ready = !model.remoteCodeInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                    && model.selectedFileURL != nil

                Button {
                    model.startConnectSender()
                } label: {
                    Text("Connect and send")
                        .font(.headline)
                        .frame(maxWidth: .infinity)
                        .frame(height: 32)
                }
                .buttonStyle(PeraPrimaryButtonStyle(tint: PeraTheme.accent(for: scheme)))
                .disabled(!ready)
                .keyboardShortcut(.return, modifiers: [.command])
            }
            .peraGlassCard()

        default:
            EmptyView()
        }
    }
}
