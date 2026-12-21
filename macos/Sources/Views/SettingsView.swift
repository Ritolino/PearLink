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
                AnimatedSegmentedSlider(
                    options: ThemeChoice.allCases,
                    selection: model.themeChoice,
                    accent: PeraTheme.accent(for: scheme),
                    label: { $0.label }
                ) { choice in
                    withAnimation(.spring(response: 0.28, dampingFraction: 0.88)) {
                        model.setTheme(choice)
                    }
                }
            }

            VStack(alignment: .leading, spacing: 8) {
                Text("Connection Mode")
                    .peraSectionLabel()
                AnimatedSegmentedSlider(
                    options: ConnectionModeModel.allCases,
                    selection: model.config.connectionMode,
                    accent: PeraTheme.accent(for: scheme),
                    label: { $0.label }
                ) { mode in
                    withAnimation(.spring(response: 0.28, dampingFraction: 0.88)) {
                        model.config.connectionMode = mode
                        model.saveConfig()
                    }
                }

                if model.config.connectionMode == .selfHosted {
                    VStack(alignment: .leading, spacing: 10) {
                        VStack(alignment: .leading, spacing: 4) {
                            Text("Server URL:")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                            TextField("https://pearlink.example.com", text: $model.config.serverUrl)
                                .textFieldStyle(.roundedBorder)
                                .onChange(of: model.config.serverUrl) { _, _ in
                                    model.serverTestState = .idle
                                    model.saveConfig()
                                }
                        }

                        VStack(alignment: .leading, spacing: 4) {
                            Text("Access Token (optional):")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                            SecureField("Pre-shared server token", text: $model.config.serverToken)
                                .textFieldStyle(.roundedBorder)
                                .onChange(of: model.config.serverToken) { _, _ in
                                    model.serverTestState = .idle
                                    model.saveConfig()
                                }
                        }

                        HStack(spacing: 10) {
                            Button {
                                model.testServerConnection()
                            } label: {
                                Label("Test connection", systemImage: "antenna.radiowaves.left.and.right")
                            }
                            .buttonStyle(PeraSecondaryButtonStyle())
                            .disabled(model.serverTestState == .testing)

                            switch model.serverTestState {
                            case .idle:
                                EmptyView()
                            case .testing:
                                ProgressView()
                                    .controlSize(.small)
                                Text("Testing...")
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                            case .ok(let msg):
                                Label(msg, systemImage: "checkmark.circle.fill")
                                    .font(.caption.weight(.semibold))
                                    .foregroundStyle(PeraTheme.success)
                            case .err(let msg):
                                Text(msg)
                                    .font(.caption)
                                    .foregroundStyle(PeraTheme.danger)
                            }
                        }

                        Toggle(isOn: $model.config.autoAccept) {
                            Text("Auto-accept incoming files in Server mode")
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .toggleStyle(.switch)
                        .tint(PeraTheme.accent(for: scheme))
                        .onChange(of: model.config.autoAccept) { _, _ in
                            model.saveConfig()
                        }

                        Text("Starts saving immediately after 6-digit pairing without confirmation prompt.")
                            .font(.caption2)
                            .foregroundStyle(.secondary)
                    }
                    .peraGlassCard()
                    .transition(.opacity.combined(with: .move(edge: .top)))
                }
            }

            VStack(alignment: .leading, spacing: 6) {
                Text("Network & Diagnostics")
                    .peraSectionLabel()
                VStack(alignment: .leading, spacing: 10) {
                    Toggle(isOn: $model.config.stunEnabled) {
                        Text("Enable public STUN for direct Internet connections")
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .toggleStyle(.switch)
                    .tint(PeraTheme.accent(for: scheme))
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

                    Toggle(isOn: $model.config.transferLogsEnabled) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Save per-transfer diagnostic log")
                            Text("Writes a redacted session log file at the end of every transfer. Off by default; no IPs, ports, or pairing codes are ever included.")
                                .font(.caption2)
                                .foregroundStyle(.secondary)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .toggleStyle(.switch)
                    .tint(PeraTheme.accent(for: scheme))
                    .onChange(of: model.config.transferLogsEnabled) { _, _ in
                        model.saveConfig()
                    }

                    VStack(alignment: .leading, spacing: 6) {
                        Text("Log folder:")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                        TextField("Path to folder where transfer logs are saved", text: $model.config.logDir)
                            .textFieldStyle(.roundedBorder)
                            .onSubmit { model.saveConfig() }
                            .onChange(of: model.config.logDir) { _, _ in
                                model.saveConfig()
                            }
                        HStack(spacing: 8) {
                            Button("Browse...") {
                                model.pickLogFolder()
                            }
                            .buttonStyle(PeraSecondaryButtonStyle())

                            Button {
                                model.openLogFolder()
                            } label: {
                                Label("Open folder", systemImage: "folder")
                            }
                            .buttonStyle(PeraSecondaryButtonStyle())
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

private struct AnimatedSegmentedSlider<Option: Identifiable & Equatable>: View {
    let options: [Option]
    let selection: Option
    let accent: Color
    let label: (Option) -> String
    let onSelect: (Option) -> Void

    var body: some View {
        let trackShape = RoundedRectangle(cornerRadius: 14, style: .continuous)
        let pillShape = RoundedRectangle(cornerRadius: 10, style: .continuous)
        let selectedIndex = options.firstIndex(of: selection) ?? 0

        GeometryReader { geo in
            let innerWidth = max(0, geo.size.width - 8)
            let count = max(1, options.count)
            let colW = innerWidth / CGFloat(count)

            ZStack(alignment: .leading) {
                pillShape
                    .fill(accent)
                    .glassEffect(.regular.tint(accent).interactive(), in: pillShape)
                    .frame(width: colW, height: 32)
                    .offset(x: CGFloat(selectedIndex) * colW)
                    .animation(.spring(response: 0.28, dampingFraction: 0.88), value: selectedIndex)

                HStack(spacing: 0) {
                    ForEach(options) { option in
                        let active = option == selection
                        Button {
                            onSelect(option)
                        } label: {
                            Text(label(option))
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
