import SwiftUI
import CoreText

// Colours and fonts from the web app's globals.css.
extension Color {
    init(dark: UInt32, light: UInt32) {
        self.init(uiColor: UIColor { t in
            let v = t.userInterfaceStyle == .dark ? dark : light
            return UIColor(red: CGFloat(v >> 16 & 0xff) / 255, green: CGFloat(v >> 8 & 0xff) / 255, blue: CGFloat(v & 0xff) / 255, alpha: 1)
        })
    }
    static let bg = Color(dark: 0x0d0e12, light: 0xf6f4ef)
    static let card = Color(dark: 0x15171c, light: 0xffffff)
    static let ink = Color(dark: 0xedebe6, light: 0x15151a)
    static let muted = Color(dark: 0x9c9aa5, light: 0x66656e)
    static let brand = Color(dark: 0x6c5ce7, light: 0x5a4ad4)
    static let brandText = Color(dark: 0xa99ff5, light: 0x4b3cc4)
    static let line = Color(dark: 0x24272e, light: 0xe3dfd6)
    static let feature = Color(dark: 0x232e38, light: 0xe4ecf2)
    static let steel = Color(dark: 0x7fa6c9, light: 0x3e6c94)
    static let good = Color(dark: 0x7ee2a8, light: 0x0f766e)
    static let star = Color(dark: 0xf6d38a, light: 0xb07412)
    static let danger = Color(dark: 0xf0a0a0, light: 0xc0392b)
    static let tint = Color.primary.opacity(0.07)
}

extension Font {
    static func serif(_ size: CGFloat, italic: Bool = false) -> Font {
        .custom(italic ? "InstrumentSerif-Italic" : "InstrumentSerif-Regular", size: size, relativeTo: .title)
    }
    static func ui(_ size: CGFloat, _ weight: String = "Regular") -> Font {
        .custom("Geist-\(weight)", size: size, relativeTo: .body)
    }
    static func mono(_ size: CGFloat) -> Font { .custom("GeistMono-Regular", size: size, relativeTo: .caption) }
}

enum Fonts {
    static func register() {
        for name in ["Geist", "GeistMono", "InstrumentSerif", "InstrumentSerif-Italic"] {
            if let url = Bundle.main.url(forResource: name, withExtension: "woff2") {
                CTFontManagerRegisterFontsForURL(url as CFURL, .process, nil)
            }
        }
    }
}

// MARK: - Shared pieces

struct Eyebrow: View {
    let text: String
    var color: Color = .muted
    init(_ text: String, color: Color = .muted) { self.text = text; self.color = color }
    var body: some View {
        Text(text.uppercased()).font(.mono(11)).tracking(1.4).foregroundStyle(color)
    }
}

struct Card<Content: View>: View {
    var fill: Color = .card
    @ViewBuilder var content: Content
    var body: some View {
        VStack(alignment: .leading, spacing: 12) { content }
            .padding(18)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(fill, in: .rect(cornerRadius: 16))
            .overlay(RoundedRectangle(cornerRadius: 16).stroke(Color.line, lineWidth: 1))
    }
}

struct Pill: ButtonStyle {
    var primary = true
    var wide = false
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.ui(15, "SemiBold")).lineLimit(1)
            .foregroundStyle(primary ? .white : Color.ink)
            .padding(.horizontal, 18)
            .frame(maxWidth: wide ? .infinity : nil, minHeight: 46)
            .background(primary ? Color.brand : Color.tint, in: .capsule)
            .contentShape(.capsule)
            .opacity(configuration.isPressed ? 0.7 : 1)
    }
}

struct Chip: View {
    let text: String
    var color: Color = .muted
    init(_ text: String, color: Color = .muted) { self.text = text; self.color = color }
    var body: some View {
        Text(text).font(.ui(12, "Medium")).lineLimit(1).foregroundStyle(color)
            .padding(.horizontal, 10).padding(.vertical, 5)
            .background(color.opacity(0.13), in: .capsule)
    }
}

struct Tile: View {
    let name: String
    var size: CGFloat = 44
    var body: some View {
        Text(String(name.prefix(1))).font(.serif(size * 0.5)).foregroundStyle(Color.steel)
            .frame(width: size, height: size)
            .background(Color.feature, in: .rect(cornerRadius: size * 0.26))
            .accessibilityHidden(true)
    }
}

struct ScoreRow: View {
    let label: String
    let value: Double
    var max: Double = 100
    var color: Color = .brand
    var body: some View {
        HStack(spacing: 12) {
            Text(label).font(.ui(14)).foregroundStyle(Color.muted).frame(width: 70, alignment: .leading)
            GeometryReader { g in
                Capsule().fill(Color.tint)
                Capsule().fill(color).frame(width: g.size.width * value / max)
            }.frame(height: 5)
            Text(max == 5 ? String(format: "%.1f", value) : "\(Int(value))").font(.mono(13)).frame(width: 30, alignment: .trailing)
        }
    }
}

/// A scrolling page on the app background with the standard margins.
struct Page<Content: View>: View {
    @ViewBuilder var content: Content
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) { content }
                .padding(.horizontal, 18).padding(.top, 8).padding(.bottom, 28)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(Color.bg)
        .foregroundStyle(Color.ink)
        .font(.ui(15))
        .scrollDismissesKeyboard(.interactively)
    }
}

struct Flow: Layout {
    var gap: CGFloat = 6
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        place(proposal.width ?? 320, subviews).size
    }
    func placeSubviews(in b: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for (v, p) in zip(subviews, place(b.width, subviews).points) {
            v.place(at: CGPoint(x: b.minX + p.x, y: b.minY + p.y), proposal: .unspecified)
        }
    }
    private func place(_ width: CGFloat, _ subviews: Subviews) -> (size: CGSize, points: [CGPoint]) {
        var x: CGFloat = 0, y: CGFloat = 0, row: CGFloat = 0, points: [CGPoint] = []
        for v in subviews {
            let s = v.sizeThatFits(.unspecified)
            if x + s.width > width, x > 0 { x = 0; y += row + gap; row = 0 }
            points.append(CGPoint(x: x, y: y)); x += s.width + gap; row = Swift.max(row, s.height)
        }
        return (CGSize(width: width, height: y + row), points)
    }
}
