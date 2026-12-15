import SwiftUI

struct ReceiveView: View {
    @Bindable var model: AppModel
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Receive a file")
                .font(.title2.weight(.bold))

            switch model.phase {
            case .idle:
                VStack(alignment: .leading, spacing: 8) {
                    Text("1. Paste the connection code from sender")
                        .peraSectionLabel()

                    TextEditor(text: $model.remoteCodeInput)
                        .font(.system(.callout, design: .monospaced))
                        .frame(height: 76)
                        .scrollContentBackground(.hidden)
                        .padding(8)
                        .background(.quaternary.opacity(0.4), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                        .overlay(alignment: .topLeading) {
                            if model.remoteCodeInput.isEmpty {
                                Text("DLO1-...")
                                    .font(.system(.callout, design: .monospaced))
                                    .foregroundStyle(.tertiary)
                                    .padding(.horizontal, 13)
                                    .padding(.vertical, 10)
                                    .allowsHitTesting(false)
                            }
                        }

                    Button {
                        model.pasteRemoteCodeFromClipboard()
                    } label: {
                        Label("Paste from clipboard", systemImage: "doc.on.clipboard")
                    }
                    .buttonStyle(PeraSecondaryButtonStyle())

                    let ready = !model.remoteCodeInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                    Button {
                        model.startGenerateAnswer()
                    } label: {
                        Text("Generate response code")
                            .font(.headline)
                            .frame(maxWidth: .infinity)
                            .frame(height: 32)
                    }
                    .buttonStyle(PeraPrimaryButtonStyle(tint: PeraTheme.accent(for: scheme)))
                    .disabled(!ready)
                    .keyboardShortcut(.return, modifiers: [.command])
                }
                .peraGlassCard()

            case .preparingCode:
                HStack(spacing: 10) {
                    ProgressView()
                        .controlSize(.small)
                    Text("Preparing response code...")
                        .font(.subheadline)
                }
                .peraGlassCard()

            case .waitingPeerCode:
                VStack(alignment: .leading, spacing: 10) {
                    Text("2. Send this response code to the sender")
                        .peraSectionLabel()

                    Text(model.answerCodeDisplay)
                        .font(.system(.callout, design: .monospaced))
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(10)
                        .background(.quaternary.opacity(0.4), in: RoundedRectangle(cornerRadius: 10, style: .continuous))

                    HStack(spacing: 10) {
                        Button {
                            model.copyToClipboard(model.answerCodeDisplay, toast: "Response code copied to clipboard.")
                        } label: {
                            Label("Copy response", systemImage: "doc.on.doc")
                        }
                        .buttonStyle(PeraSecondaryButtonStyle())

                        ProgressView()
                            .controlSize(.small)
                        Text("Waiting for sender to connect...")
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                    }

                    Button("Cancel") {
                        model.resetSession()
                    }
                    .buttonStyle(PeraSecondaryButtonStyle())
                }
                .peraGlassCard()

            case .connecting:
                HStack(spacing: 10) {
                    ProgressView()
                        .controlSize(.small)
                    Text("Establishing direct connection...")
                        .font(.subheadline)
                }
                .peraGlassCard()

            case .waitingAccept(let offer):
                VStack(alignment: .leading, spacing: 8) {
                    Text("Incoming file")
                        .font(.headline)

                    Text("Name: \(offer.sanitizedName)")
                        .font(.subheadline.weight(.medium))
                    Text("Size: \(Formatters.bytes(offer.size))")
                        .font(.subheadline)

                    if !offer.peerNickname.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                        Text("From: \(offer.peerNickname)")
                            .font(.subheadline)
                    }

                    if let offset = offer.resumableOffset {
                        Label(
                            "Auto-resume available from \(Formatters.bytes(offset))",
                            systemImage: "arrow.trianglehead.2.clockwise"
                        )
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(PeraTheme.accent(for: scheme))
                    }

                    Divider()

                    Text("Connection: \(offer.connKind)")
                        .font(.subheadline)
                    Label("Verification code (SAS): \(offer.sasCode)", systemImage: "checkmark.shield.fill")
                        .font(.subheadline.weight(.bold))
                        .foregroundStyle(PeraTheme.success)

                    VStack(spacing: 8) {
                        Button {
                            model.respondIncoming(accept: true)
                        } label: {
                            Label("Accept & Save", systemImage: "checkmark")
                                .font(.headline)
                                .frame(maxWidth: .infinity)
                                .frame(height: 32)
                        }
                        .buttonStyle(PeraPrimaryButtonStyle(tint: PeraTheme.accent(for: scheme)))

                        Button {
                            model.respondIncoming(accept: false)
                        } label: {
                            Label("Decline", systemImage: "xmark")
                                .frame(maxWidth: .infinity)
                                .frame(height: 28)
                        }
                        .buttonStyle(PeraSecondaryButtonStyle())
                    }
                    .padding(.top, 4)
                }
                .peraGlassCard()

            case .transferring(let state):
                TransferringView(model: model, state: state)

            case .completed(let summary, let isSender):
                CompletedView(model: model, summary: summary, isSender: isSender)

            case .failed(let err):
                FailedView(model: model, message: err)

            case .waitingShortCode:
                EmptyView()
            }
        }
    }
}
