import SwiftUI
import UniformTypeIdentifiers

/// The founder's own pitch deck: add, replace, remove, show or hide.
struct DeckCard: View {
    @Environment(Book.self) private var book
    @Environment(Session.self) private var session
    @State private var choosing = false
    @State private var removing = false
    @State private var busy: String?
    @State private var problem: String?
    @State private var unread = false
    @State private var open: WebPage?
    private static let types = [UTType.pdf] + ["pptx", "ppt"].compactMap { UTType(filenameExtension: $0) }
    private var paid: Bool { session.me?.isBasic == true || session.me?.isPro == true }

    var body: some View {
        Card {
            HStack {
                Text("Pitch deck").font(.serif(23)); Spacer()
                if book.hasDeck, busy == nil, !unread, book.missing.count < Pitch.sections.count { Chip("Read by Kevin", color: .brandText) }
                if book.hasDeck, busy == nil {
                    Menu {
                        Button("Replace", systemImage: "arrow.up.doc") { choosing = true }
                        if paid { Button("Fill profile from deck", systemImage: "sparkles") { run("Kevin is reading") { try await book.fillFromDeck() } } }
                        Button("Remove", systemImage: "trash", role: .destructive) { removing = true }
                    } label: { Image(systemName: "ellipsis").frame(width: 44, height: 44) }.accessibilityLabel("Deck options")
                }
            }
            if let busy { Loader(label: busy) } else if book.hasDeck { deck } else {
                Text("PDF or PowerPoint, up to 50 MB.").foregroundStyle(Color.muted)
                Button("Upload your deck") { choosing = true }.buttonStyle(Pill(wide: true))
            }
            if let problem { Text(problem).font(.ui(14)).foregroundStyle(Color.danger) }
        }
        .fileImporter(isPresented: $choosing, allowedContentTypes: Self.types) { picked in
            if case .success(let url) = picked { upload(url) }
        }
        .confirmationDialog("Remove your deck?", isPresented: $removing, titleVisibility: .visible) {
            Button("Remove deck", role: .destructive) { run("Removing") { try await book.removeDeck(); return nil } }
        } message: { Text("The file is deleted. Your pitch stays.") }
        .sheet(item: $open) { SafariView(url: $0.id).ignoresSafeArea() }
    }

    @ViewBuilder private var deck: some View {
        if let e = book.extras {
            if let u = e.deckCoverUrl.filled.flatMap({ URL(string: $0) }) {
                AsyncImage(url: u) { p in
                    if let image = p.image { image.resizable().scaledToFit() } else if p.error == nil { Color.tint.aspectRatio(16 / 9, contentMode: .fit) }
                }.clipShape(.rect(cornerRadius: 10)).accessibilityHidden(true)
            }
            let recent = book.deckViews.count { $0.viewedAt > .now.addingTimeInterval(-30 * 86400) }
            let line = [e.deckPages.map { "\($0) page\($0 == 1 ? "" : "s")" }, e.deckUploadedAt.map { "uploaded \($0.ago)" }, recent > 0 ? "\(recent) view\(recent == 1 ? "" : "s") in 30 days" : nil].compactMap { $0 }.joined(separator: " · ")
            if !line.isEmpty { Text(line).font(.ui(14)).foregroundStyle(Color.muted) }
        }
        let shown = book.startup?.deckPublic ?? true
        Toggle(shown ? "Shown to investors" : "Hidden · on request", isOn: Binding { shown } set: { on in
            problem = nil
            Task { do { try await book.setDeckPublic(on) } catch { problem = error.localizedDescription } }
        }).tint(.brand)
        if let u = book.startup?.pitchDeckUrl.filled.flatMap({ URL(string: $0) }) {
            Button("Open") { open = WebPage(id: u) }.buttonStyle(Pill(primary: false, wide: true))
        }
    }

    private func upload(_ url: URL) {
        run(paid ? "Kevin is reading" : "Uploading") {
            let file = try await Task.detached {
                let allowed = url.startAccessingSecurityScopedResource()
                defer { if allowed { url.stopAccessingSecurityScopedResource() } }
                if let size = try url.resourceValues(forKeys: [.fileSizeKey]).fileSize, size > 50_000_000 {
                    throw APIError(status: 400, message: "That file is over 50 MB. Save a smaller version and try again.")
                }
                return API.Upload(name: url.lastPathComponent, type: UTType(filenameExtension: url.pathExtension)?.preferredMIMEType ?? "application/pdf", data: try Data(contentsOf: url))
            }.value
            return try await book.uploadDeck(file)
        }
    }

    private func run(_ label: String, _ work: @escaping () async throws -> String?) {
        busy = label; problem = nil; unread = false
        Task {
            do { if try await work() != nil { unread = true; problem = "Your deck is saved, but Kevin couldn't read it. Try again, or fill in your pitch yourself." } }
            catch { problem = error.localizedDescription }
            busy = nil
        }
    }
}

struct WebPage: Identifiable { let id: URL }

struct DeckRequestCard: View {
    @Environment(Book.self) private var book
    let request: DeckRequest
    @State private var busy = false
    @State private var problem: String?
    var body: some View {
        Card(fill: .feature) {
            Text("\(request.firm.filled ?? request.name ?? "An investor") would like to see your deck").font(.serif(23)).fixedSize(horizontal: false, vertical: true)
            if request.firm.filled != nil, let n = request.name.filled { Text(n).font(.ui(14)).foregroundStyle(Color.muted) }
            if let m = request.message.filled { Text(m) }
            HStack {
                Button("Share deck") { answer(true) }.buttonStyle(Pill())
                Button("Decline") { answer(false) }.buttonStyle(Pill(primary: false))
            }.disabled(busy)
            if let problem { Text(problem).font(.ui(14)).foregroundStyle(Color.danger) }
        }
    }
    private func answer(_ share: Bool) {
        busy = true; problem = nil
        Task { do { try await book.answer(request, share: share) } catch { problem = error.localizedDescription }; busy = false }
    }
}

/// Opens another founder's deck, or asks for it when it's hidden.
struct DeckButton: View {
    @Environment(Book.self) private var book
    let startup: UUID
    let url: String
    let shown: Bool
    @State private var state: String?
    @State private var busy = false
    @State private var problem: String?
    @State private var open: WebPage?
    private struct Access: Decodable { let canView: Bool; let requestStatus: String? }
    private struct Link: Decodable { let url: String }
    private struct Status: Decodable { let status: String }
    /// Kept in metatron's own storage: needs a link made for this viewer.
    private var stored: Bool { url.range(of: #"/deck/[0-9a-f]{32}"#, options: .regularExpression) != nil }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Button(action: tap) {
                if busy { ProgressView() } else { Text(state == "ask" ? "Request deck" : state == "pending" ? "Deck requested" : state == "declined" ? "Deck not shared" : "Open deck") }
            }
            .buttonStyle(Pill(primary: false, wide: true)).disabled(busy || state == "pending" || state == "declined")
            if let problem { Text(problem).font(.ui(14)).foregroundStyle(Color.danger) }
        }
        .task {
            guard stored, !shown, let a: Access = try? await book.request({ try await API.shared.get("/deck-requests/access/\(startup.path)") }) else { return }
            state = a.canView ? nil : a.requestStatus == "pending" || a.requestStatus == "declined" ? a.requestStatus : "ask"
        }
        .sheet(item: $open) { SafariView(url: $0.id).ignoresSafeArea() }
    }
    private func tap() {
        busy = true; problem = nil
        Task {
            do {
                if state == "ask" {
                    let s: Status = try await book.request { try await API.shared.post("/deck-requests", ["startup_user_id": startup.path]) }
                    state = s.status == "approved" ? nil : s.status
                    if state == nil { try await show() }
                } else { try await show() }
            } catch let e as APIError where e.status == 403 { state = "ask" }
            catch { problem = error.localizedDescription }
            busy = false
        }
    }
    private func show() async throws {
        if stored {
            let l: Link = try await book.request { try await API.shared.get("/deck-requests/open/\(startup.path)") }
            open = URL(string: l.url).map(WebPage.init)
        } else {
            open = url.webURL.map(WebPage.init)
            try? await API.shared.run("POST", "/deck-views/\(startup.path)")
        }
    }
}

// MARK: - Reviews

struct ReviewLine: Identifiable { let id: UUID; let stars: Int; let label: String; let comment: String?; let at: Date }

struct ReviewsCard: View {
    let title: String
    let stars: Double?
    let count: Int
    let reviews: [ReviewLine]
    var body: some View {
        Card {
            HStack(alignment: .firstTextBaseline) {
                Text(title).font(.serif(23)); Spacer()
                if let stars { Text("★ \(stars.oneDecimal) (\(count))").font(.ui(15, "SemiBold")).foregroundStyle(Color.star) }
            }
            if reviews.isEmpty { Text("No reviews yet.").foregroundStyle(Color.muted) }
            ForEach(reviews) { r in
                Divider()
                Text(String(repeating: "★", count: r.stars)).foregroundStyle(Color.star).accessibilityLabel("\(r.stars) out of 5 stars")
                if let c = r.comment.filled { Text(c).fixedSize(horizontal: false, vertical: true) }
                Text("\(r.label) · \(r.at.ago)").font(.ui(13)).foregroundStyle(Color.muted)
            }
        }
    }
}

struct Stars: View {
    let label: String
    @Binding var value: Int
    var body: some View {
        HStack(spacing: 0) {
            Text(label).font(.ui(15, "Medium")); Spacer()
            ForEach(1..<6) { i in
                Button { value = i } label: { Image(systemName: i <= value ? "star.fill" : "star").font(.title3).foregroundStyle(Color.star).frame(width: 40, height: 44) }
                    .accessibilityLabel("\(label): \(i) star\(i == 1 ? "" : "s")").accessibilityAddTraits(i == value ? .isSelected : [])
            }
        }
    }
}
