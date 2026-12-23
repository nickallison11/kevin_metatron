import SwiftUI

@main struct MockupApp: App {
    @State private var store = Store()
    init() { Fonts.register() }
    var body: some Scene {
        WindowGroup {
            RootView().environment(store).tint(.brandText)
                .preferredColorScheme(store.theme == "System" ? nil : store.theme == "Dark" ? .dark : .light)
        }
    }
}

struct RootView: View {
    @Environment(Store.self) private var store
    var body: some View {
        @Bindable var store = store
        if store.signedIn {
            TabView(selection: $store.tab) {
                Tab("Dashboard", systemImage: "square.grid.2x2", value: .dashboard) { DashboardView() }
                Tab("Browse", systemImage: "magnifyingglass", value: .browse) { BrowseView() }
                Tab(store.role == .founder ? "My Investors" : "My Founders", systemImage: "person.2", value: .network) { NetworkView() }
                Tab("Profile", systemImage: store.role == .founder ? "building.2" : "person.crop.circle", value: .profile) { ProfileView() }
                Tab("Kevin", systemImage: "bubble.left.and.text.bubble.right", value: .kevin) { KevinView() }
            }
            .id(store.role)
            .sheet(item: $store.opened) { MatchSheet(id: $0.id).environment(store) }
        } else {
            WelcomeView()
        }
    }
}

/// Logo, bell and account button on the main screens.
struct TopBar: ViewModifier {
    @Environment(Store.self) private var store
    @State private var account = false
    @State private var bell = false
    func body(content: Content) -> some View {
        content
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .principal) {
                    Image("logo").resizable().scaledToFit().frame(height: 30).accessibilityLabel("metatron")
                }
                ToolbarItemGroup(placement: .topBarTrailing) {
                    Button { bell = true; store.unread = false } label: { Image(systemName: store.unread ? "bell.badge" : "bell") }.accessibilityLabel("Notifications")
                    Button { account = true } label: { Image(systemName: "person.crop.circle") }.accessibilityLabel("Account")
                }
            }
            .sheet(isPresented: $account) { AccountView().environment(store) }
            .sheet(isPresented: $bell) { NotificationsView().environment(store).presentationDetents([.medium, .large]) }
    }
}
extension View { func topBar() -> some View { modifier(TopBar()) } }

// MARK: - Welcome

struct WelcomeView: View {
    @Environment(Store.self) private var store
    @State private var choice: Role = .founder
    @State private var details = false
    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 18) {
                Image("logo").resizable().scaledToFit().frame(height: 52).accessibilityLabel("metatron")
                Spacer()
                (Text("Who are you looking to ").font(.serif(44)) + Text("meet?").font(.serif(44, italic: true)).foregroundStyle(Color.steel))
                    .fixedSize(horizontal: false, vertical: true)
                Text("Pick one and Kevin takes it from there.").foregroundStyle(Color.muted)
                option(.founder, "Investors for my startup", "I'm a founder raising a round")
                option(.investor, "Startups to invest in", "I'm an investor or angel")
                Button("Continue") { details = true }.buttonStyle(Pill(wide: true)).padding(.top, 8)
                Button("I already have an account") { enter() }
                    .font(.ui(15, "Medium")).frame(maxWidth: .infinity, minHeight: 44)
            }
            .padding(24).font(.ui(16)).foregroundStyle(Color.ink)
            .background(Color.bg)
            .navigationDestination(isPresented: $details) { SignUpDetails(role: choice, done: enter) }
        }
    }
    private func enter() { store.role = choice; store.signedIn = true }
    private func option(_ role: Role, _ title: String, _ hint: String) -> some View {
        Button { choice = role } label: {
            HStack {
                VStack(alignment: .leading, spacing: 3) {
                    Text(title).font(.ui(17, "SemiBold"))
                    Text(hint).font(.ui(14)).foregroundStyle(Color.muted)
                }
                Spacer()
                Image(systemName: choice == role ? "checkmark.circle.fill" : "circle").foregroundStyle(choice == role ? Color.brandText : .muted)
            }
            .padding(18).background(Color.card, in: .rect(cornerRadius: 16))
            .overlay(RoundedRectangle(cornerRadius: 16).stroke(choice == role ? Color.brand : .line, lineWidth: choice == role ? 2 : 1))
        }.buttonStyle(.plain).accessibilityAddTraits(choice == role ? .isSelected : [])
    }
}

struct SignUpDetails: View {
    let role: Role
    let done: () -> Void
    @State private var email = ""
    @State private var phone = ""
    @State private var channel = "App only"
    var body: some View {
        Page {
            Text("Let's get introduced.").font(.serif(36))
            field("Email address", text: $email, keyboard: .emailAddress)
            field("Mobile number", text: $phone, keyboard: .phonePad)
            Text("Where should Kevin also reach you?").font(.ui(15, "Medium")).padding(.top, 6)
            Picker("Channel", selection: $channel) {
                ForEach(["App only", "WhatsApp", "Telegram"], id: \.self) { Text($0) }
            }.pickerStyle(.segmented)
            Button("Create my account", action: done).buttonStyle(Pill(wide: true)).padding(.top, 10)
            Text("Mockup: nothing is sent, and you can leave the fields empty.").font(.ui(13)).foregroundStyle(Color.muted)
        }
    }
    private func field(_ label: String, text: Binding<String>, keyboard: UIKeyboardType) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(label).font(.ui(14, "Medium"))
            TextField(label, text: text).keyboardType(keyboard).textInputAutocapitalization(.never).modifier(FieldBox())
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
