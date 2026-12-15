import SwiftUI
import UniformTypeIdentifiers

struct HomeView: View {
    @Bindable var model: AppModel
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        VStack(spacing: 14) {
            GlassEffectContainer(spacing: 12) {
                VStack(spacing: 10) {
                    Button {
                        if model.config.connectionMode == .selfHosted {
                            model.pickFileFromPanel()
                        } else {
                            model.resetSession()
                            model.navigate(to: .send)
                        }
                    } label: {
                        HStack(spacing: 10) {
                            Image(systemName: "arrow.up.circle.fill")
                                .font(.title3)
                            Text("Send a file")
                                .font(.headline)
                        }
                        .frame(maxWidth: .infinity)
                        .frame(height: 46)
                    }
                    .buttonStyle(PeraPrimaryButtonStyle(tint: PeraTheme.accent(for: scheme), cornerRadius: 15))

                    if model.config.connectionMode == .selfHosted {
                        VStack(alignment: .leading, spacing: 8) {
                            Text("Receive with 6-digit code")
                                .peraSectionLabel()
                            HStack(spacing: 8) {
                                TextField("482-915", text: $model.shortCodeInput)
                                    .font(.system(.title3, design: .monospaced).weight(.semibold))
                                    .textFieldStyle(.roundedBorder)
                                    .onSubmit {
                                        if model.shortCodeInput.filter(\.isNumber).count == 6 {
                                            model.startServerReceive()
                                        }
                                    }

                                let ready = model.shortCodeInput.filter(\.isNumber).count == 6
                                Button {
                                    model.startServerReceive()
                                } label: {
                                    Label("Receive", systemImage: "arrow.down.circle.fill")
                                        .font(.headline)
                                }
                                .buttonStyle(PeraSecondaryButtonStyle())
                                .disabled(!ready)
                            }
                        }
                        .peraGlassCard()
                    } else {
                        Button {
                            model.resetSession()
                            model.navigate(to: .receive)
                        } label: {
                            HStack(spacing: 10) {
                                Image(systemName: "arrow.down.circle.fill")
                                    .font(.title3)
                                Text("Receive a file")
                                    .font(.headline)
                            }
                            .frame(maxWidth: .infinity)
                            .frame(height: 46)
                        }
                        .buttonStyle(PeraSecondaryButtonStyle(cornerRadius: 15))
                    }
                }
            }

            dropZone

            if !model.interrupted.isEmpty {
                interruptedCard
            }

            VStack(alignment: .leading, spacing: 6) {
                Label(
                    model.config.connectionMode == .selfHosted
                        ? "Direct P2P • Self-Hosted Signaling"
                        : "100% Direct P2P • Zero servers",
                    systemImage: "lock.shield.fill"
                )
                .font(.caption.weight(.semibold))
                .foregroundStyle(PeraTheme.success)

                HStack(spacing: 6) {
                    Text("Display name:")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    Text(model.config.nickname.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                         ? "Not set"
                         : model.config.nickname.trimmingCharacters(in: .whitespacesAndNewlines))
                        .font(.caption.weight(.semibold))
                }

                HStack(alignment: .top, spacing: 6) {
                    Text("Downloads folder:")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    Text(model.config.downloadDir)
                        .font(.caption)
                        .lineLimit(2)
                        .truncationMode(.middle)
                }
            }
            .peraGlassCard()
        }
    }

    private var dropZone: some View {
        let accent = PeraTheme.accent(for: scheme)
        return Button {
            model.pickFileFromPanel()
        } label: {
            VStack(spacing: 8) {
                Image(systemName: model.isDropTargeted ? "arrow.down.doc.fill" : "folder.badge.plus")
                    .font(.system(size: 30, weight: .medium))
                    .foregroundStyle(model.isDropTargeted ? accent : .secondary)
                    .scaleEffect(model.isDropTargeted ? 1.08 : 1.0)
                    .animation(PeraTheme.spring, value: model.isDropTargeted)

                Text("Drop a file here to send")
                    .font(.subheadline.weight(.semibold))
                Text("or click here to browse your Mac")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            .frame(maxWidth: .infinity)
            .frame(height: 148)
            .contentShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
        }
        .buttonStyle(.plain)
        .glassEffect(
            model.isDropTargeted ? .regular.tint(accent.opacity(0.18)).interactive() : .regular.interactive(),
            in: RoundedRectangle(cornerRadius: 16, style: .continuous)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 16, style: .continuous)
                .strokeBorder(
                    model.isDropTargeted ? accent : Color.secondary.opacity(0.35),
                    style: StrokeStyle(lineWidth: 1.5, dash: [7, 5])
                )
        )
        .onDrop(of: [.fileURL], isTargeted: $model.isDropTargeted) { providers in
            guard let provider = providers.first(where: {
                $0.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier)
            }) else {
                return false
            }
            provider.loadItem(forTypeIdentifier: UTType.fileURL.identifier, options: nil) { item, _ in
                let url: URL? = if let data = item as? Data {
                    URL(dataRepresentation: data, relativeTo: nil)
                } else if let direct = item as? URL {
                    direct
                } else {
                    nil
                }
                guard let fileURL = url else { return }
                Task { @MainActor in
                    model.resetSession()
                    model.selectFile(fileURL)
                    model.navigate(to: .send)
                }
            }
            return true
        }
    }

    private var interruptedCard: some View {
        let accent = PeraTheme.accent(for: scheme)
        let entries = model.interrupted.recentCombined(limit: 3)
        return VStack(alignment: .leading, spacing: 8) {
            Text("Interrupted transfers")
                .peraSectionLabel()

            ForEach(entries) { entry in
                switch entry {
                case .outgoing(let item):
                    HStack(spacing: 10) {
                        Image(systemName: "arrow.up.circle.fill")
                            .font(.title3)
                            .foregroundStyle(accent)

                        VStack(alignment: .leading, spacing: 2) {
                            Text(item.fileName)
                                .font(.subheadline.weight(.semibold))
                                .lineLimit(1)
                                .truncationMode(.middle)
                            Text(
                                item.sentBytes > 0
                                    ? "Outgoing • \(Formatters.bytes(item.sentBytes)) / \(Formatters.bytes(item.totalSize))"
                                    : "Outgoing • \(Formatters.bytes(item.totalSize))"
                            )
                            .font(.caption.monospacedDigit())
                            .foregroundStyle(.secondary)
                        }

                        Spacer(minLength: 6)

                        Button {
                            model.resumeInterruptedSend(item)
                        } label: {
                            Label("Resume", systemImage: "play.fill")
                                .font(.caption.weight(.semibold))
                        }
                        .buttonStyle(PeraSecondaryButtonStyle(hoverTint: accent))

                        Button {
                            model.removeInterruptedSend(filePath: item.filePath)
                        } label: {
                            Image(systemName: "xmark")
                                .font(.caption.weight(.semibold))
                        }
                        .buttonStyle(PeraSecondaryButtonStyle(hoverTint: PeraTheme.danger))
                        .help("Remove from list (keeps original file)")
                    }

                case .incoming(let item):
                    let pct = item.totalSize > 0
                        ? Int((Double(item.downloadedBytes) / Double(item.totalSize) * 100.0).rounded())
                        : 0
                    HStack(spacing: 10) {
                        Image(systemName: "arrow.down.circle.fill")
                            .font(.title3)
                            .foregroundStyle(PeraTheme.warning)

                        VStack(alignment: .leading, spacing: 2) {
                            Text(item.sanitizedName)
                                .font(.subheadline.weight(.semibold))
                                .lineLimit(1)
                                .truncationMode(.middle)
                            Text("Partial • \(Formatters.bytes(item.downloadedBytes)) / \(Formatters.bytes(item.totalSize)) (\(pct)%)")
                                .font(.caption.monospacedDigit())
                                .foregroundStyle(.secondary)
                        }

                        Spacer(minLength: 6)

                        Button {
                            model.deletePartial(finalPath: item.finalPath)
                        } label: {
                            Label("Delete", systemImage: "trash")
                                .font(.caption.weight(.semibold))
                        }
                        .buttonStyle(PeraSecondaryButtonStyle(hoverTint: PeraTheme.danger))
                        .help("Delete partial file and free disk space")
                    }
                }
            }
        }
        .peraGlassCard()
    }
}
