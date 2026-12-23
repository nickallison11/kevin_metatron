import SwiftUI

/// Logos and photos, kept in memory. (AsyncImage doesn't try again when a
/// load is interrupted, for example by scrolling.)
@MainActor final class Logos {
    struct Logo { let image: UIImage; let light: Bool }
    static let shared = Logos()
    private var known: [URL: Logo] = [:]
    private var loading: [URL: Task<Logo?, Never>] = [:]

    func cached(_ url: URL) -> Logo? { known[url] }

    func load(_ url: URL) async -> Logo? {
        if let l = known[url] { return l }
        let task = loading[url] ?? Task.detached {
            guard let (data, _) = try? await URLSession.shared.data(from: url), let full = UIImage(data: data) else { return nil }
            // Tiles are at most 60 points: keep a small copy.
            let scale = min(1, 240 / max(full.size.width, full.size.height, 1))
            let image = await full.byPreparingThumbnail(ofSize: CGSize(width: full.size.width * scale, height: full.size.height * scale)) ?? full
            return Logo(image: image, light: Self.isLight(image))
        }
        loading[url] = task
        let logo = await task.value
        loading[url] = nil
        known[url] = logo
        return logo
    }

    /// A see-through logo drawn in light colours, which needs a dark backing.
    nonisolated private static func isLight(_ image: UIImage) -> Bool {
        let n = 48
        var px = [UInt8](repeating: 0, count: n * n * 4)
        guard let cg = image.cgImage,
              let c = CGContext(data: &px, width: n, height: n, bitsPerComponent: 8, bytesPerRow: n * 4, space: CGColorSpaceCreateDeviceRGB(),
                                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
        c.draw(cg, in: CGRect(x: 0, y: 0, width: n, height: n))
        var clear = 0, seen = 0, sum = 0.0
        for i in stride(from: 0, to: px.count, by: 4) {
            let a = Double(px[i + 3])
            if a < 200 { clear += 1 }
            if a > 40 { seen += 1; sum += (0.2126 * Double(px[i]) + 0.7152 * Double(px[i + 1]) + 0.0722 * Double(px[i + 2])) / a }
        }
        return Double(clear) > 0.08 * Double(n * n) && seen > 0 && sum / Double(seen) > 0.7
    }
}

/// A company's logo or a person's photo; the first letter until it loads, or when there's none.
struct Tile: View {
    let name: String
    var size: CGFloat = 44
    var url: String?
    var fill: Color = .feature
    @State private var logo: Logos.Logo?
    private var address: URL? { url.filled.flatMap { URL(string: $0) } }

    var body: some View {
        Group {
            if let logo = logo ?? address.flatMap({ Logos.shared.cached($0) }) {
                Image(uiImage: logo.image).resizable().scaledToFit().frame(width: size, height: size)
                    .background(logo.light ? Color(white: 0.08) : .white)
                    .clipShape(.rect(cornerRadius: size * 0.26))
                    .overlay(RoundedRectangle(cornerRadius: size * 0.26).stroke(Color.line, lineWidth: 1))
            } else {
                Text(name.prefix(1).uppercased()).font(.serif(size * 0.5)).foregroundStyle(Color.steel)
                    .frame(width: size, height: size).background(fill, in: .rect(cornerRadius: size * 0.26))
            }
        }
        .accessibilityHidden(true)
        .task(id: address) { logo = if let address { await Logos.shared.load(address) } else { nil } }
    }
}
