import SwiftUI
import UniformTypeIdentifiers

struct RootView: View {
    @Bindable var model: AppModel
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        ZStack(alignment: .bottom) {
            PeraBackground()

            VStack(spacing: 14) {
                headerBar

                ScrollView {
                    VStack(alignment: .leading, spacing: 14) {
                        switch model.screen {
                        case .home:
                            HomeView(model: model)
                        case .send:
                            SendView(model: model)
                        case .receive:
                            ReceiveView(model: model)
                        case .settings:
                            SettingsView(model: model)
                        }
                    }
                    .padding(.bottom, model.toastMessage != nil ? 58 : 12)
                }
                .scrollIndicators(.hidden)
            }
            .padding(20)

            if let toast = model.toastMessage {
                HStack(spacing: 8) {
                    Image(systemName: "checkmark.circle.fill")
                        .foregroundStyle(PeraTheme.accent(for: scheme))
                    Text(toast)
                        .font(.footnote.weight(.semibold))
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 10)
                .glassEffect(
                    .regular.tint(PeraTheme.accent(for: scheme).opacity(0.15)),
                    in: RoundedRectangle(cornerRadius: 13, style: .continuous)
                )
                .padding(.bottom, 18)
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        .onAppear {
            model.applyAppearance()
        }
        .onDrop(of: [.fileURL], isTargeted: nil) { providers in
            handleFileDrop(providers: providers)
        }
    }

    private var headerBar: some View {
        GlassEffectContainer(spacing: 12) {
            HStack(spacing: 12) {
                PeraLogoView(size: 38)

                VStack(alignment: .leading, spacing: 1) {
                    Text("PearLink")
                        .font(.title3.weight(.bold))
                    Text("Version \(model.appVersion) • Direct P2P")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }

                Spacer()

                if model.screen == .home {
                    Button {
                        model.navigate(to: .settings)
                    } label: {
                        Label("Settings", systemImage: "gearshape.fill")
                            .font(.subheadline.weight(.medium))
                    }
                    .buttonStyle(PeraSecondaryButtonStyle(cornerRadius: 10))
                } else {
                    Button {
                        model.navigateHome()
                    } label: {
                        Label("Home", systemImage: "chevron.left")
                            .font(.subheadline.weight(.medium))
                    }
                    .buttonStyle(PeraSecondaryButtonStyle(cornerRadius: 10))
                }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .glassEffect(.regular, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        }
    }

    private func handleFileDrop(providers: [NSItemProvider]) -> Bool {
        guard let provider = providers.first(where: { $0.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) }) else {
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
                if model.config.connectionMode == .selfHosted {
                    model.startServerSend()
                } else {
                    model.navigate(to: .send)
                }
            }
        }
        return true
    }
}
