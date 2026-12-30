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
    @Environment(\.isEnabled) private var on
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.ui(15, "SemiBold")).lineLimit(1)
            .foregroundStyle(primary ? .white : Color.ink)
            .padding(.horizontal, 18)
            .frame(maxWidth: wide ? .infinity : nil, minHeight: 46)
            .background(primary ? Color.brand : Color.tint, in: .capsule)
            .contentShape(.capsule)
            .opacity(!on ? 0.5 : configuration.isPressed ? 0.7 : 1)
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

extension Double { var oneDecimal: String { String(format: "%.1f", self) } }

struct ScoreRow: View {
    let label: String
    let value: Double
    var max: Double = 100
    var color: Color = .brand
    var showsMax = false
    var body: some View {
        HStack(spacing: 12) {
            Text(label).font(.ui(14)).foregroundStyle(Color.muted).frame(width: 70, alignment: .leading)
            GeometryReader { g in
                Capsule().fill(Color.tint)
                Capsule().fill(color).frame(width: g.size.width * value / max)
            }.frame(height: 5)
            Text(max == 5 ? value.oneDecimal : showsMax ? "\(Int(value))/\(Int(max))" : "\(Int(value))").font(.mono(13)).frame(width: showsMax ? 48 : 30, alignment: .trailing)
        }
    }
}

/// metatron's loading state: the logo, "Loading" and a thin sliding line.
struct Loader: View {
    var label = "Loading"
    @State private var moving = false
    @Environment(\.accessibilityReduceMotion) private var still
    var body: some View {
        HStack(spacing: 12) {
            Image("logo").resizable().scaledToFit().frame(height: 30)
            VStack(alignment: .leading, spacing: 7) {
                Text(label.uppercased()).font(.mono(11)).tracking(3).foregroundStyle(Color.muted)
                GeometryReader { g in
                    Rectangle().fill(Color.brand).frame(width: g.size.width / 3)
                        .offset(x: still ? 0 : moving ? g.size.width : -g.size.width / 3)
                        .animation(still ? nil : .easeInOut(duration: 1.3).repeatForever(autoreverses: false), value: moving)
                }.frame(height: 1).background(Color.tint).clipped()
            }.fixedSize()
        }
        .frame(maxWidth: .infinity).padding(.vertical, 10)
        .onAppear { moving = true }
        .accessibilityElement(children: .ignore).accessibilityLabel(label)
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
            v.place(at: CGPoint(x: b.minX + p.x, y: b.minY + p.y), proposal: ProposedViewSize(width: b.width, height: nil))
        }
    }
    private func place(_ width: CGFloat, _ subviews: Subviews) -> (size: CGSize, points: [CGPoint]) {
        var x: CGFloat = 0, y: CGFloat = 0, row: CGFloat = 0, points: [CGPoint] = []
        for v in subviews {
            // Never wider than the row: a long one wraps or shortens.
            let s = v.sizeThatFits(ProposedViewSize(width: width, height: nil))
            if x + s.width > width, x > 0 { x = 0; y += row + gap; row = 0 }
            points.append(CGPoint(x: x, y: y)); x += s.width + gap; row = Swift.max(row, s.height)
        }
        return (CGSize(width: width, height: y + row), points)
    }
}
