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
                        model.resetSession()
                        model.navigate(to: .send)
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

            dropZone

            VStack(alignment: .leading, spacing: 6) {
                Label("100% Direct P2P • Zero servers", systemImage: "lock.shield.fill")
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
}
