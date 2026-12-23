import SwiftUI

@main struct MetatronApp: App {
    @State private var session: Session
    @AppStorage("theme") private var theme = "System"
    init() {
        Fonts.register()
        _session = State(initialValue: Session())
    }
    var body: some Scene {
        WindowGroup {
            RootView().environment(session).tint(.brandText)
                .preferredColorScheme(theme == "System" ? nil : theme == "Dark" ? .dark : .light)
        }
    }
}

struct RootView: View {
    @Environment(Session.self) private var session
    var body: some View {
        Group {
            switch session.phase {
            case .starting: Splash { ProgressView() }
            case .unreachable:
                Splash {
                    Text(APIError.offline.message).foregroundStyle(Color.muted)
                    Button("Try again") { Task { await session.start() } }.buttonStyle(Pill(primary: false))
                    Button("Sign out") { Task { await session.signOut() } }.frame(minHeight: 44)
                }
            case .signedOut: SignInView()
            case .signedIn(let me): MainView(me: me, session: session).id(me.id)
            }
        }
        .task { await session.start() }
    }
}

struct Splash<Content: View>: View {
    @ViewBuilder var content: Content
    var body: some View {
        VStack(spacing: 18) {
            Image("logo").resizable().scaledToFit().frame(height: 56).accessibilityLabel("metatron")
            content
        }.font(.ui(16)).padding(30).frame(maxWidth: .infinity, maxHeight: .infinity).background(Color.bg).foregroundStyle(Color.ink)
    }
}

struct MainView: View {
    let me: Me
    @State private var store: Store
    @State private var chat: Conversation
    @State private var book: Book
    init(me: Me, session: Session) {
        self.me = me
        _store = State(initialValue: Store(role: me.kind))
        _chat = State(initialValue: Conversation(session: session))
        _book = State(initialValue: Book(role: me.kind, session: session))
    }
    var body: some View {
        TabView(selection: $store.tab) {
            Tab("Kevin", systemImage: "bubble.left.and.text.bubble.right", value: .kevin) { KevinView() }
            if me.kind != .connector {
                Tab("Dashboard", systemImage: "square.grid.2x2", value: .dashboard) { DashboardView() }
                // These three aren't connected to the backend yet.
                Tab("Browse", systemImage: "magnifyingglass", value: .browse) { BrowseView() }
                Tab(me.kind == .founder ? "My Investors" : "My Founders", systemImage: "person.2", value: .network) { NetworkView() }
                Tab("Profile", systemImage: me.kind == .founder ? "building.2" : "person.crop.circle", value: .profile) { ProfileView() }
            }
        }
        // Match links from Kevin open the match here, not in the browser.
        .environment(\.openURL, OpenURLAction { url in
            guard let match = OpenMatch(url: url) else { return .systemAction }
            book.opened = match
            return .handled
        })
        .sheet(item: $book.opened) { MatchSheet(id: $0.id) }
        .environment(store).environment(chat).environment(book)
    }
}

extension View {
    /// `sample` marks a screen that still shows made-up data.
    func topBar(sample: Bool = false) -> some View { modifier(TopBar(sample: sample)) }
}

/// Logo and account button on the main screens.
struct TopBar: ViewModifier {
    let sample: Bool
    @State private var account = false
    func body(content: Content) -> some View {
        content
            .safeAreaInset(edge: .top, spacing: 0) {
                if sample {
                    Text("Sample data").font(.ui(13, "Medium")).foregroundStyle(Color.star)
                        .frame(maxWidth: .infinity).padding(.vertical, 6).background(Color.bg)
                }
            }
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .principal) {
                    Image("logo").resizable().scaledToFit().frame(height: 30).accessibilityLabel("metatron")
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button { account = true } label: { Image(systemName: "person.crop.circle") }.accessibilityLabel("Account")
                }
            }
            .sheet(isPresented: $account) { AccountView() }
    }
}

struct AccountView: View {
    @Environment(Session.self) private var session
    @Environment(\.dismiss) private var dismiss
    @AppStorage("theme") private var theme = "System"
    var body: some View {
        NavigationStack {
            Rows {
                if let me = session.me {
                    Section {
                        LabeledContent("Email", value: me.email)
                        LabeledContent("Plan", value: me.plan)
                        LabeledContent("Kevin also on", value: me.messagingApp ?? "Email")
                    }
                }
                Section {
                    Picker("Theme", selection: $theme) { ForEach(["System", "Light", "Dark"], id: \.self) { Text($0) } }
                    Link("Settings on the website", destination: Config.web.appending(path: "login"))
                }
                Section { Button("Sign out", role: .destructive) { dismiss(); Task { await session.signOut() } } }
            }
            .font(.ui(16)).scrollContentBackground(.hidden).background(Color.bg)
            .navigationTitle(session.me?.name ?? "Account").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .topBarTrailing) { Button { dismiss() } label: { Image(systemName: "xmark") }.accessibilityLabel("Close") } }
        }
    }
}

struct FieldBox: ViewModifier {
    func body(content: Content) -> some View {
        content.padding(.horizontal, 14).frame(minHeight: 50)
            .background(Color.card, in: .rect(cornerRadius: 12))
            .overlay(RoundedRectangle(cornerRadius: 12).stroke(Color.line, lineWidth: 1))
    }
}
