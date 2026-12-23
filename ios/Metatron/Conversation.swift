import SwiftUI

struct ChatMessage: Decodable, Identifiable, Equatable {
    let id: UUID
    let role, text: String
    let channel: String?
    let kind: String
    let createdAt: Date
    var mine: Bool { role == "user" }
    var via: String? { ["whatsapp": "WhatsApp", "telegram": "Telegram"][channel ?? ""] }
}

/// The one conversation with Kevin, over every channel. The server keeps it.
@MainActor @Observable final class Conversation {
    struct Pending: Equatable {
        let text: String
        /// The newest message before this one, by the server's clock.
        let after: Date
        var failed: String?
    }

    private(set) var messages: [ChatMessage] = []
    private(set) var hasMore = false
    private(set) var loaded = false
    private(set) var loadingOlder = false
    private(set) var problem: String?
    /// The message being sent, until the server has saved it.
    private(set) var pending: Pending?
    var waiting: Bool { pending != nil && pending?.failed == nil }

    private struct Page: Decodable { let messages: [ChatMessage]; let hasMore: Bool }
    private let session: Session
    init(session: Session) { self.session = session }

    func refresh() async {
        do {
            let page: Page = try await API.shared.get("/kevin/conversation")
            // A gap (more new messages than one page): start again from the newest.
            if let last = messages.last, page.hasMore, !page.messages.contains(where: { $0.id == last.id }) { messages = [] }
            let first = messages.isEmpty
            merge(page.messages)
            if first { hasMore = page.hasMore }
            loaded = true; problem = nil
        } catch { report(error) }
    }

    func loadOlder() async {
        guard hasMore, !loadingOlder, let first = messages.first else { return }
        loadingOlder = true
        defer { loadingOlder = false }
        do {
            let page: Page = try await API.shared.get("/kevin/conversation?before=\(first.id.uuidString.lowercased())")
            merge(page.messages); hasMore = page.hasMore
        } catch { report(error) }
    }

    func send(_ text: String) async {
        guard pending == nil else { return }
        pending = Pending(text: text, after: messages.last?.createdAt ?? .distantPast)
        do {
            let saved: [ChatMessage] = try await API.shared.post("/kevin/conversation", ["message": text])
            merge(saved); pending = nil; problem = nil
        } catch let e as APIError where e.maybeSent {
            // The connection dropped, but Kevin may still be answering.
            for _ in 0..<8 {
                await refresh()
                if pending == nil { return }
                try? await Task.sleep(for: .seconds(4))
            }
            pending?.failed = e.message
        } catch {
            pending?.failed = error.localizedDescription
            report(error)
        }
    }
    func retry() async {
        guard let p = pending, p.failed != nil else { return }
        pending = nil
        await send(p.text)
    }
    func discard() { if pending?.failed != nil { pending = nil } }

    private func merge(_ new: [ChatMessage]) {
        let known = Set(messages.map(\.id))
        let fresh = new.filter { !known.contains($0.id) }
        guard !fresh.isEmpty else { return }
        messages = (messages + fresh).sorted { ($0.createdAt, $0.mine ? 0 : 1, $0.id.uuidString) < ($1.createdAt, $1.mine ? 0 : 1, $1.id.uuidString) }
        // It arrived after all, even if we had given up on it.
        if let p = pending, fresh.contains(where: { $0.mine && $0.channel == "app" && $0.text == p.text && $0.createdAt > p.after }) { pending = nil }
    }
    private func report(_ error: Error) {
        if error is CancellationError { return }
        if (error as? APIError)?.status == 401 { session.expired(); return }
        if (error as? APIError)?.status != 429 { problem = error.localizedDescription }
    }
}
