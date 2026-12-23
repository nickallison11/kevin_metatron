import SwiftUI

struct KevinView: View {
    @Environment(Store.self) private var store
    @State private var draft = ""
    @FocusState private var focused: Bool
    private var chat: [Message] { store.chats[store.role]! }
    private var ideas: [String] {
        store.role == .founder ? ["Show my best match", "Prep me for a call", "Draft a follow-up"] : ["Show my best match", "What's new this week?", "Log a meeting"]
    }
    var body: some View {
        NavigationStack {
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 10) {
                        Eyebrow("Today").frame(maxWidth: .infinity).padding(.vertical, 6)
                        ForEach(chat) { bubble($0) }
                        if store.typing { Text("Kevin is typing…").font(.ui(14)).foregroundStyle(Color.muted) }
                        Color.clear.frame(height: 1).id("end")
                    }.padding(.horizontal, 16)
                }
                .defaultScrollAnchor(.bottom)
                .scrollDismissesKeyboard(.interactively)
                .onChange(of: chat.count) { withAnimation { proxy.scrollTo("end") } }
                .onChange(of: focused) { withAnimation { proxy.scrollTo("end") } }
            }
            .safeAreaInset(edge: .bottom) { composer }
            .background(Color.bg).foregroundStyle(Color.ink)
            .navigationTitle("Kevin").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    NavigationLink { ChannelsView() } label: { Image(systemName: "point.3.connected.trianglepath.dotted") }.accessibilityLabel("Connect Kevin")
                }
            }
        }
    }

    @ViewBuilder private func bubble(_ m: Message) -> some View {
        VStack(alignment: m.mine ? .trailing : .leading, spacing: 6) {
            Text(m.text).font(.ui(16)).foregroundStyle(m.mine ? .white : Color.ink)
                .padding(.horizontal, 15).padding(.vertical, 11)
                .background(m.mine ? Color.brand : .card, in: .rect(cornerRadius: 18))
            if let via = m.via { Text("via \(via)").font(.ui(12)).foregroundStyle(Color.muted).padding(.horizontal, 6) }
            if let id = m.matchID, let p = store.party(id) { matchCard(p) }
        }
        .frame(maxWidth: 310, alignment: m.mine ? .trailing : .leading)
        .frame(maxWidth: .infinity, alignment: m.mine ? .trailing : .leading)
    }

    private func matchCard(_ p: Party) -> some View {
        Card {
            HStack(spacing: 10) {
                Tile(name: p.name, size: 38)
                VStack(alignment: .leading, spacing: 1) { Text(p.name).font(.ui(16, "SemiBold")); Text(p.money).font(.ui(13)).foregroundStyle(Color.muted) }
                Spacer()
                if let f = p.fit { Chip("\(f)% fit", color: .good) }
            }
            if p.intro == .none {
                HStack {
                    Button("Details") { store.opened = p }.buttonStyle(Pill(primary: false))
                    Button("Introduce us") { store.set(p.id, .requested) }.buttonStyle(Pill(wide: true))
                }
            } else { IntroChip(intro: p.intro) }
        }
    }

    private var composer: some View {
        VStack(spacing: 10) {
            ScrollView(.horizontal) {
                HStack(spacing: 8) {
                    ForEach(ideas, id: \.self) { i in
                        Button { store.send(i) } label: { Text(i).font(.ui(14, "Medium")).padding(.horizontal, 14).frame(minHeight: 38).background(Color.tint, in: .capsule) }.buttonStyle(.plain)
                    }
                }.padding(.horizontal, 16)
            }.scrollIndicators(.hidden)
            HStack(spacing: 8) {
                Menu { Button("Photo", systemImage: "photo") {}; Button("File or deck", systemImage: "doc") {} } label: { Image(systemName: "plus").font(.title3).frame(width: 44, height: 44) }.accessibilityLabel("Attach")
                TextField("Message Kevin", text: $draft, axis: .vertical).font(.ui(16)).lineLimit(1...4).focused($focused).padding(.vertical, 6).modifier(FieldBox())
                Button {
                    let t = draft.trimmingCharacters(in: .whitespacesAndNewlines)
                    guard !t.isEmpty else { return }
                    draft = ""; store.send(t)
                } label: { Image(systemName: draft.isEmpty ? "mic" : "arrow.up.circle.fill").font(.title2).frame(width: 44, height: 44) }
                    .accessibilityLabel(draft.isEmpty ? "Record a voice note" : "Send")
            }.padding(.horizontal, 8)
        }.padding(.vertical, 8).background(Color.bg)
    }
}

struct ChannelsView: View {
    @State private var push = true
    @State private var also = "WhatsApp"
    var body: some View {
        Page {
            Text("Connect Kevin").font(.serif(34))
            Text("One conversation, wherever you write to him.").foregroundStyle(Color.muted)
            Card {
                Text("In this app").font(.serif(23))
                Toggle("Notifications", isOn: $push).tint(.brand)
            }
            Card {
                Text("Your messaging app").font(.serif(23))
                Picker("Messaging app", selection: $also) { ForEach(["None", "WhatsApp", "Telegram"], id: \.self) { Text($0) } }.pickerStyle(.segmented)
                Text(push ? "Kevin messages you first in this app. You can still write to him on \(also == "None" ? "WhatsApp or Telegram once connected" : also)." : also == "None" ? "Kevin will email you instead." : "Kevin messages you on \(also).").font(.ui(14)).foregroundStyle(Color.muted)
            }
            Card {
                Text("Your favourite AI").font(.serif(23))
                ForEach(["Claude", "ChatGPT", "Gemini", "Grok"], id: \.self) { n in
                    HStack { Text(n); Spacer(); Chip(n == "Claude" ? "Connected" : "Connect", color: n == "Claude" ? .good : .brandText) }.frame(minHeight: 32)
                }
            }
        }.navigationBarTitleDisplayMode(.inline)
    }
}
