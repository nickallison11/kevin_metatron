import SwiftUI

struct KevinView: View {
    @Environment(Session.self) private var session
    @Environment(Conversation.self) private var chat
    @Environment(Store.self) private var store
    @Environment(\.scenePhase) private var phase
    @State private var draft = ""
    @FocusState private var focused: Bool
    @State private var box = CGRect.zero
    private var ideas: [String] {
        switch session.me?.kind {
        case .founder: ["Show my best match", "Prep me for a call", "Draft a follow-up"]
        case .investor: ["Show my best match", "What's new this week?"]
        default: []
        }
    }

    var body: some View {
        NavigationStack {
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 10) {
                        if chat.hasMore { older }
                        ForEach(Array(chat.messages.enumerated()), id: \.element.id) { i, m in
                            let before = i > 0 ? chat.messages[i - 1] : nil
                            if before.map({ !Calendar.current.isDate($0.createdAt, inSameDayAs: m.createdAt) }) ?? true { day(m.createdAt) }
                            let next = i + 1 < chat.messages.count ? chat.messages[i + 1] : nil
                            Bubble(text: m.text, mine: m.mine, via: next?.via == m.via && next?.mine == m.mine ? nil : m.via).id(m.id)
                        }
                        if let p = chat.pending { pending(p) }
                        if chat.waiting { Text("Kevin is typing…").font(.ui(14)).foregroundStyle(Color.muted) }
                        Color.clear.frame(height: 1).id("end")
                    }.padding(.top, 8)
                }
                // Padding on the lazy stack got lost when the theme changed (bubbles at the screen's edge).
                .contentMargins(.horizontal, 16, for: .scrollContent)
                .defaultScrollAnchor(.bottom)
                .scrollDismissesKeyboard(.interactively)
                .overlay { empty }
                .onChange(of: chat.messages.last?.id) { withAnimation { proxy.scrollTo("end") } }
                // Older messages were added above: stay where the reader was.
                .onChange(of: chat.messages.first?.id) { old, _ in
                    if let old, chat.messages.contains(where: { $0.id == old }) { proxy.scrollTo(old, anchor: .top) }
                }
                .onChange(of: chat.pending) { withAnimation { proxy.scrollTo("end") } }
                .onChange(of: focused) { if focused { withAnimation { proxy.scrollTo("end") } } }
            }
            .safeAreaInset(edge: .bottom) { composer }
            .background(Color.bg).foregroundStyle(Color.ink)
            .topBar()
        }
        // A tap anywhere outside the message box closes the keyboard, which covers the tabs. Links and buttons still work.
        .simultaneousGesture(SpatialTapGesture(coordinateSpace: .global).onEnded { if !box.contains($0.location) { focused = false } })
        .onChange(of: store.draft, initial: true) {
            guard let text = store.draft else { return }
            store.draft = nil
            draft = text; focused = true
        }
        // Messages from WhatsApp or Telegram show up while the chat is open.
        .task(id: phase) {
            while phase == .active, !Task.isCancelled {
                if !chat.waiting { await chat.refresh() }
                try? await Task.sleep(for: .seconds(15))
            }
        }
    }

    @ViewBuilder private var empty: some View {
        if chat.messages.isEmpty, chat.pending == nil {
            if chat.loaded {
                Text("Say hi to Kevin").font(.serif(30))
            } else if let p = chat.problem {
                VStack(spacing: 14) {
                    Text(p).foregroundStyle(Color.muted).multilineTextAlignment(.center)
                    Button("Try again") { Task { await chat.refresh() } }.buttonStyle(Pill(primary: false))
                }.padding(30)
            } else { ProgressView() }
        }
    }

    private var older: some View {
        Button { Task { await chat.loadOlder() } } label: { if chat.loadingOlder { ProgressView() } else { Text("Earlier messages") } }
            .font(.ui(14, "Medium")).frame(maxWidth: .infinity, minHeight: 44)
    }

    private func day(_ d: Date) -> some View {
        let f = DateFormatter()
        f.dateStyle = .medium; f.timeStyle = .none; f.doesRelativeDateFormatting = true
        return Eyebrow(f.string(from: d)).frame(maxWidth: .infinity).padding(.vertical, 6)
    }

    @ViewBuilder private func pending(_ p: Conversation.Pending) -> some View {
        Bubble(text: p.text, mine: true, via: nil).opacity(p.failed == nil ? 1 : 0.6)
        if let why = p.failed {
            VStack(alignment: .trailing, spacing: 6) {
                Text(Bubble.linked(why, color: .brandText)).font(.ui(14)).foregroundStyle(Color.danger).multilineTextAlignment(.trailing)
                HStack(spacing: 18) {
                    Button("Delete") { chat.discard() }
                    Button("Try again") { Task { await chat.retry() } }
                }.font(.ui(14, "Medium")).frame(minHeight: 44)
            }.frame(maxWidth: .infinity, alignment: .trailing)
        }
    }

    private var composer: some View {
        VStack(spacing: 10) {
            if draft.isEmpty, chat.pending == nil, !ideas.isEmpty {
                ScrollView(.horizontal) {
                    HStack(spacing: 8) {
                        ForEach(ideas, id: \.self) { i in
                            Button { send(i) } label: { Text(i).font(.ui(14, "Medium")).padding(.horizontal, 14).frame(minHeight: 38).background(Color.tint, in: .capsule) }.buttonStyle(.plain)
                        }
                    }.padding(.horizontal, 16)
                }.scrollIndicators(.hidden)
            }
            HStack(alignment: .bottom, spacing: 4) {
                TextField("Message Kevin", text: $draft, axis: .vertical).font(.ui(16)).lineLimit(1...5).focused($focused).padding(.vertical, 6).modifier(FieldBox())
                Button { send(draft) } label: {
                    Image(systemName: "arrow.up.circle.fill").font(.system(size: 30)).foregroundStyle(canSend ? Color.brand : Color.muted.opacity(0.4)).frame(width: 48, height: 50)
                }.buttonStyle(.plain).disabled(!canSend).accessibilityLabel("Send")
            }.onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { box = $0 }
                .padding(.leading, 16).padding(.trailing, 8)
        }.padding(.vertical, 8).background(Color.bg)
    }

    private var canSend: Bool { chat.pending == nil && !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    private func send(_ text: String) {
        let t = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !t.isEmpty, chat.pending == nil else { return }
        if text == draft { draft = "" }
        Task { await chat.send(t) }
    }
}

struct Bubble: View {
    let text: String
    let mine: Bool
    let via: String?
    var body: some View {
        VStack(alignment: mine ? .trailing : .leading, spacing: 5) {
            Text(Self.linked(text, color: mine ? .white : .brandText)).font(.ui(16)).foregroundStyle(mine ? .white : Color.ink)
                .textSelection(.enabled)
                .padding(.horizontal, 15).padding(.vertical, 11)
                .background(mine ? Color.brand : .card, in: .rect(cornerRadius: 18))
            if let via { Text("via \(via)").font(.ui(12)).foregroundStyle(Color.muted).padding(.horizontal, 6) }
        }
        .frame(maxWidth: 310, alignment: mine ? .trailing : .leading)
        .frame(maxWidth: .infinity, alignment: mine ? .trailing : .leading)
    }

    private static let detector = try? NSDataDetector(types: NSTextCheckingResult.CheckingType.link.rawValue)

    /// Web and email links are tappable; long ones (signed match links) are shortened.
    static func linked(_ text: String, color: Color) -> AttributedString {
        var out = AttributedString()
        var at = text.startIndex
        for m in detector?.matches(in: text, range: NSRange(text.startIndex..., in: text)) ?? [] {
            guard let r = Range(m.range, in: text), let url = m.url, ["http", "https", "mailto"].contains(url.scheme?.lowercased()) else { continue }
            out += AttributedString(String(text[at..<r.lowerBound]))
            var link = AttributedString(label(url, String(text[r])))
            link.link = url; link.foregroundColor = color; link.underlineStyle = .single
            out += link
            at = r.upperBound
        }
        return out + AttributedString(String(text[at...]))
    }
    private static func label(_ url: URL, _ shown: String) -> String {
        guard shown.count > 45, let host = url.host() else { return shown }
        let path = url.path()
        return host + (path.count > 14 ? path.prefix(12) + "…" : path)
    }
}
