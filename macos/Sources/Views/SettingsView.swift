import SwiftUI

struct SettingsView: View {
    @Bindable var model: AppModel
    @Environment(\.openURL) private var openURL
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Settings")
                .font(.title2.weight(.bold))

            VStack(alignment: .leading, spacing: 6) {
                Text("Local nickname (optional)")
                    .peraSectionLabel()
                TextField("e.g. Alex", text: $model.config.nickname)
                    .textFieldStyle(.roundedBorder)
                    .onChange(of: model.config.nickname) { _, _ in
                        model.saveConfig()
                    }
                    .peraGlassCard()
            }

            VStack(alignment: .leading, spacing: 6) {
                Text("Default Downloads folder")
                    .peraSectionLabel()
                VStack(alignment: .leading, spacing: 8) {
                    Text(model.config.downloadDir)
                        .font(.caption)
                        .textSelection(.enabled)
                    Button {
                        model.pickDownloadFolder()
                    } label: {
                        Text("Change folder...")
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(PeraSecondaryButtonStyle())
                }
                .peraGlassCard()
            }

            VStack(alignment: .leading, spacing: 6) {
                Text("Theme")
                    .peraSectionLabel()
                ThemeSliderView(
                    selection: model.themeChoice,
                    accent: PeraTheme.accent(for: scheme)
                ) { choice in
                    withAnimation(.spring(response: 0.28, dampingFraction: 0.88)) {
                        model.setTheme(choice)
                    }
                }
            }

            VStack(alignment: .leading, spacing: 6) {
                Text("Network & Diagnostics")
                    .peraSectionLabel()
                VStack(alignment: .leading, spacing: 10) {
                    Toggle(
                        "Enable public STUN for direct Internet connections",
                        isOn: $model.config.stunEnabled
                    )
                    .onChange(of: model.config.stunEnabled) { _, _ in
                        model.saveConfig()
                    }

                    VStack(alignment: .leading, spacing: 4) {
                        Text("STUN servers (comma-separated):")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                        TextField("stun.l.google.com:19302", text: $model.stunServersText)
                            .textFieldStyle(.roundedBorder)
                            .onSubmit { model.commitStunServers() }
                            .onChange(of: model.stunServersText) { _, _ in
                                model.commitStunServers()
                            }
                    }

                    Button {
                        model.exportDiagnostics()
                    } label: {
                        Label("Export redacted diagnostics log", systemImage: "doc.text")
                    }
                    .buttonStyle(PeraSecondaryButtonStyle())

                    Text("App data: \(model.dataDir)")
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                        .textSelection(.enabled)
                }
                .peraGlassCard()
            }

            VStack(alignment: .leading, spacing: 6) {
                Text("About & Updates")
                    .peraSectionLabel()
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 10) {
                        Button {
                            openURL(UpdateChecker.repoURL)
                        } label: {
                            Label("GitHub Repository", systemImage: "safari")
                        }
                        .buttonStyle(PeraSecondaryButtonStyle())

                        Button {
                            model.checkForUpdates()
                        } label: {
                            Label("Check for updates", systemImage: "arrow.trianglehead.2.clockwise")
                        }
                        .buttonStyle(PeraSecondaryButtonStyle())
                        .disabled(model.updateState == .checking)
                    }

                    switch model.updateState {
                    case .idle:
                        EmptyView()
                    case .checking:
                        HStack(spacing: 8) {
                            ProgressView()
                                .controlSize(.small)
                            Text("Checking GitHub for updates...")
                                .font(.caption)
                        }
                    case .upToDate(let v):
                        Label("Up to date (\(v))", systemImage: "checkmark.circle.fill")
                            .font(.caption)
                            .foregroundStyle(PeraTheme.success)
                    case .available(let version, let url):
                        HStack(spacing: 10) {
                            Text("Update available: \(version)")
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(PeraTheme.accent(for: scheme))
                            if let releaseURL = URL(string: url) {
                                Button("Open release page") {
                                    openURL(releaseURL)
                                }
                                .buttonStyle(PeraSecondaryButtonStyle(cornerRadius: 8, horizontalPadding: 10, verticalPadding: 4))
                            }
                        }
                    case .message(let msg):
                        Text(msg)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }
                .peraGlassCard()
            }
        }
    }
}

private struct ThemeSliderView: View {
    let selection: ThemeChoice
    let accent: Color
    let onSelect: (ThemeChoice) -> Void

    var body: some View {
        let trackShape = RoundedRectangle(cornerRadius: 14, style: .continuous)
        let pillShape = RoundedRectangle(cornerRadius: 10, style: .continuous)
        let selectedIndex = selection.rawValue

        GeometryReader { geo in
            let innerWidth = max(0, geo.size.width - 8)
            let colW = innerWidth / CGFloat(ThemeChoice.allCases.count)

            ZStack(alignment: .leading) {
                pillShape
                    .fill(accent)
                    .glassEffect(.regular.tint(accent).interactive(), in: pillShape)
                    .frame(width: colW, height: 32)
                    .offset(x: CGFloat(selectedIndex) * colW)
                    .animation(.spring(response: 0.28, dampingFraction: 0.88), value: selectedIndex)

                HStack(spacing: 0) {
                    ForEach(ThemeChoice.allCases) { choice in
                        let active = choice == selection
                        Button {
                            onSelect(choice)
                        } label: {
                            Text(choice.label)
                                .font(.subheadline.weight(active ? .semibold : .medium))
                                .foregroundStyle(active ? Color.white : Color.primary)
                                .frame(width: colW, height: 32)
                                .contentShape(pillShape)
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
            .padding(4)
        }
        .frame(maxWidth: .infinity)
        .frame(height: 40)
        .glassEffect(.regular, in: trackShape)
    }
}
