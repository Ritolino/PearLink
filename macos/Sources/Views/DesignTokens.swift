import AppKit
import SwiftUI

enum PeraTheme {
    // Brand palette aligned with Windows v1.0.0 & BRAND_GUIDELINES.md
    static let electricBlue = Color(red: 0.0, green: 87.0 / 255.0, blue: 1.0)     // #0057FF
    static let brightBlue = Color(red: 41.0 / 255.0, green: 121.0 / 255.0, blue: 1.0) // #2979FF
    static let deepNavy = Color(red: 7.0 / 255.0, green: 15.0 / 255.0, blue: 29.0 / 255.0) // #070F1D
    static let navyWell = Color(red: 10.0 / 255.0, green: 22.0 / 255.0, blue: 40.0 / 255.0) // #0A1628
    static let softIce = Color(red: 245.0 / 255.0, green: 248.0 / 255.0, blue: 1.0) // #F5F8FF

    static let success = Color(red: 16.0 / 255.0, green: 185.0 / 255.0, blue: 129.0 / 255.0)
    static let warning = Color(red: 245.0 / 255.0, green: 158.0 / 255.0, blue: 11.0 / 255.0)
    static let danger = Color(red: 239.0 / 255.0, green: 68.0 / 255.0, blue: 68.0 / 255.0)

    // Critically damped Apple spring for fluid interruptible transitions
    static let spring = Animation.spring(response: 0.34, dampingFraction: 1.0)

    static func accent(for scheme: ColorScheme) -> Color {
        scheme == .dark ? brightBlue : electricBlue
    }
}

struct PeraBackground: View {
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        ZStack {
            if scheme == .dark {
                LinearGradient(
                    colors: [PeraTheme.deepNavy, PeraTheme.navyWell],
                    startPoint: .topLeading,
                    endPoint: .bottomTrailing
                )
            } else {
                LinearGradient(
                    colors: [Color.white, PeraTheme.softIce],
                    startPoint: .topLeading,
                    endPoint: .bottomTrailing
                )
            }

            // Subtle radial ambient glow so Liquid Glass refraction has depth without noise
            RadialGradient(
                colors: [
                    PeraTheme.accent(for: scheme).opacity(scheme == .dark ? 0.14 : 0.08),
                    .clear,
                ],
                center: .topTrailing,
                startRadius: 20,
                endRadius: 420
            )
        }
        .ignoresSafeArea()
    }
}

struct PeraGlassCardModifier: ViewModifier {
    var cornerRadius: CGFloat = 16
    var padding: CGFloat = 14

    func body(content: Content) -> some View {
        content
            .padding(padding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .glassEffect(.regular, in: RoundedRectangle(cornerRadius: cornerRadius, style: .continuous))
    }
}

extension View {
    func peraGlassCard(cornerRadius: CGFloat = 16, padding: CGFloat = 14) -> some View {
        modifier(PeraGlassCardModifier(cornerRadius: cornerRadius, padding: padding))
    }

    func peraSectionLabel() -> some View {
        self
            .font(.caption.weight(.semibold))
            .foregroundStyle(.secondary)
            .textCase(.uppercase)
            .tracking(0.6)
    }
}

struct PeraPrimaryButtonStyle: ButtonStyle {
    var tint: Color
    var cornerRadius: CGFloat = 14

    func makeBody(configuration: Configuration) -> some View {
        BodyView(configuration: configuration, tint: tint, cornerRadius: cornerRadius)
    }

    private struct BodyView: View {
        @Environment(\.isEnabled) private var isEnabled
        private var hoverState = SwiftUI.State(wrappedValue: false)
        let configuration: Configuration
        let tint: Color
        let cornerRadius: CGFloat

        var body: some View {
            let isHovered = hoverState.wrappedValue
            let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
            configuration.label
                .foregroundStyle(.white.opacity(isEnabled ? 1.0 : 0.55))
                .padding(.horizontal, 14)
                .padding(.vertical, 8)
                .contentShape(shape)
                .background(
                    shape.fill(isEnabled ? tint : Color.gray.opacity(0.35))
                )
                .glassEffect(
                    isEnabled ? .regular.tint(tint).interactive() : .regular,
                    in: shape
                )
                .brightness(isEnabled && isHovered ? 0.08 : 0.0)
                .scaleEffect(configuration.isPressed ? 0.975 : 1.0)
                .animation(.easeOut(duration: 0.16), value: isHovered)
                .animation(.spring(response: 0.22, dampingFraction: 1.0), value: configuration.isPressed)
                .onHover { hoverState.wrappedValue = $0 }
        }
    }
}

struct PeraSecondaryButtonStyle: ButtonStyle {
    var hoverTint: Color? = nil
    var cornerRadius: CGFloat = 12
    var horizontalPadding: CGFloat = 12
    var verticalPadding: CGFloat = 7

    func makeBody(configuration: Configuration) -> some View {
        BodyView(
            configuration: configuration,
            hoverTint: hoverTint,
            cornerRadius: cornerRadius,
            horizontalPadding: horizontalPadding,
            verticalPadding: verticalPadding
        )
    }

    private struct BodyView: View {
        @Environment(\.isEnabled) private var isEnabled
        @Environment(\.colorScheme) private var scheme
        private var hoverState = SwiftUI.State(wrappedValue: false)
        let configuration: Configuration
        let hoverTint: Color?
        let cornerRadius: CGFloat
        let horizontalPadding: CGFloat
        let verticalPadding: CGFloat

        var body: some View {
            let isHovered = hoverState.wrappedValue && isEnabled
            let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
            let accent = PeraTheme.accent(for: scheme)

            configuration.label
                .foregroundStyle(isHovered && hoverTint != nil ? Color.white : Color.primary)
                .opacity(isEnabled ? 1.0 : 0.5)
                .padding(.horizontal, horizontalPadding)
                .padding(.vertical, verticalPadding)
                .contentShape(shape)
                .background {
                    if isHovered, let hoverTint {
                        shape.fill(hoverTint)
                    }
                }
                .glassEffect(
                    isHovered
                        ? .regular.tint((hoverTint ?? accent).opacity(hoverTint != nil ? 0.9 : 0.22)).interactive()
                        : .regular.interactive(),
                    in: shape
                )
                .overlay {
                    if isHovered && hoverTint == nil {
                        shape.strokeBorder(accent.opacity(0.45), lineWidth: 1.0)
                    }
                }
                .scaleEffect(configuration.isPressed ? 0.975 : 1.0)
                .animation(.easeOut(duration: 0.16), value: isHovered)
                .animation(.spring(response: 0.22, dampingFraction: 1.0), value: configuration.isPressed)
                .onHover { hoverState.wrappedValue = $0 }
        }
    }
}

struct PeraLogoView: View {
    var size: CGFloat = 38

    private static let iconImage: NSImage? = {
        if let url = Bundle.main.url(forResource: "peralink-icon", withExtension: "png"),
           let img = NSImage(contentsOf: url) {
            return img
        }
        return NSApp?.applicationIconImage
    }()

    var body: some View {
        Group {
            if let img = Self.iconImage {
                Image(nsImage: img)
                    .resizable()
                    .interpolation(.high)
                    .antialiased(true)
            } else {
                Image(systemName: "arrow.left.arrow.right.circle.fill")
                    .resizable()
                    .foregroundStyle(PeraTheme.brightBlue)
            }
        }
        .frame(width: size, height: size)
        .clipShape(RoundedRectangle(cornerRadius: size * 0.22, style: .continuous))
    }
}
