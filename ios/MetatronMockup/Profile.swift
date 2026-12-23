import SwiftUI

struct ProfileView: View {
    @Environment(Store.self) private var store
    @State private var showDeck = true
    @State private var texts: [String: String] = [
        "Overview": "Kariba Pay lets small shops take card payments on any phone, with money in their account the next morning.",
        "Problem & solution": "Card machines cost too much for small shops. Ours is an app.",
        "Market & model": "4 million small shops in our first three countries. We take 1.4% per payment.",
        "Traction": "1,200 paying shops, growing 18% a month.",
        "The raise": "$750k seed round.", "Use of funds": "",
        "Thesis": "I back founders building payments and trade infrastructure in growing markets.",
        "About you": "Former payments operator. I answer every founder, including when it's a no.",
        "Pass message": "Thank you for sharing your company with us. It isn't the right fit today.",
    ]
    @State private var editing: String?
    @State private var draft = ""
    private var founder: Bool { store.role == .founder }
    var body: some View {
        NavigationStack {
            Page {
                HStack(spacing: 14) {
                    Tile(name: founder ? "Kariba" : "Tidewell", size: 60)
                    VStack(alignment: .leading, spacing: 3) {
                        Text(founder ? "Kariba Pay" : "Tidewell Partners").font(.serif(30))
                        Text(founder ? "Card payments on any phone" : "Amara Lindqvist · Partner").foregroundStyle(Color.muted)
                    }
                }
                if founder { founderTop } else { investorTop }
                ForEach(founder ? ["Overview", "Problem & solution", "Market & model", "Traction", "The raise", "Use of funds"] : ["Thesis", "About you", "Pass message"], id: \.self) { section($0) }
                Card {
                    Text(founder ? "Team" : "Investment team").font(.serif(23))
                    ForEach(founder ? [("Thandi Moyo", "Founder & CEO"), ("Pieter Louw", "CTO")] : [("Amara Lindqvist", "Partner"), ("Oskar Dahl", "Analyst")], id: \.0) { m in
                        HStack { Text(m.0).font(.ui(15, "Medium")); Spacer(); Text(m.1).foregroundStyle(Color.muted) }
                    }
                }
            }
            .topBar()
            .sheet(item: Binding(get: { editing.map(Named.init) }, set: { editing = $0?.id })) { s in
                NavigationStack {
                    TextEditor(text: $draft).font(.ui(17)).scrollContentBackground(.hidden).padding(14).background(Color.bg)
                        .navigationTitle(s.id).navigationBarTitleDisplayMode(.inline)
                        .toolbar {
                            ToolbarItem(placement: .cancellationAction) { Button("Cancel") { editing = nil } }
                            ToolbarItem(placement: .confirmationAction) { Button("Save") { texts[s.id] = draft; editing = nil } }
                        }
                }.presentationDetents([.medium, .large])
            }
        }
    }
    private struct Named: Identifiable { let id: String }

    private func section(_ name: String) -> some View {
        Card {
            HStack { Text(name).font(.serif(23)); Spacer(); Button("Edit") { edit(name) }.font(.ui(15, "Medium")).frame(minHeight: 32) }
            if let t = texts[name], !t.isEmpty { Text(t) } else { Button("Add it so investors get the full picture") { edit(name) } }
        }
    }
    private func edit(_ name: String) { draft = texts[name] ?? ""; editing = name }

    @ViewBuilder private var founderTop: some View {
        Card {
            HStack { Text("Pitch deck").font(.serif(23)); Spacer(); Chip("Read by Kevin", color: .brandText) }
            Text("Uploaded 24 Oct · 14 pages · 4 views").font(.ui(14)).foregroundStyle(Color.muted)
            Toggle(showDeck ? "Shown to investors" : "Hidden · on request", isOn: $showDeck).tint(.brand)
            HStack { Button("Replace") {}.buttonStyle(Pill(primary: false, wide: true)); Button("Fill from deck") {}.buttonStyle(Pill(wide: true)) }
        }
        Card {
            Text("Company").font(.serif(23))
            row("Stage", "Seed"); row("Sectors", "FinTech"); row("Country", "South Africa"); row("Website", "example.com")
        }
    }
    @ViewBuilder private var investorTop: some View {
        Card {
            HStack { Text("Investor Score").font(.serif(23)); Spacer(); Text("90").font(.serif(36)) }
            Text("Founders see this next to your name.").font(.ui(14)).foregroundStyle(Color.muted)
        }
        Card {
            Text("What you invest in").font(.serif(23))
            row("Stages", "Pre-seed, Seed"); row("Sectors", "FinTech, SaaS"); row("Cheque size", "$250k – $1M"); row("Based in", "Sweden"); row("Website", "example.com")
        }
    }
    private func row(_ l: String, _ v: String) -> some View { HStack { Text(l).foregroundStyle(Color.muted); Spacer(); Text(v).font(.ui(15, "Medium")) } }
}

// MARK: - Account, settings, notifications

struct AccountView: View {
    @Environment(Store.self) private var store
    @Environment(\.dismiss) private var dismiss
    var body: some View {
        @Bindable var store = store
        NavigationStack {
            Rows {
                Section("Mockup only") {
                    Picker("View as", selection: $store.role) { ForEach(Role.allCases, id: \.self) { Text($0.rawValue) } }.pickerStyle(.segmented)
                }
                Section {
                    NavigationLink { PlanView() } label: { LabeledContent("Plan", value: "Basic") }
                    VStack(alignment: .leading, spacing: 8) { Text("Kevin usage this month"); ProgressView(value: 0.34).tint(.brand) }
                }
                Section {
                    NavigationLink("Account and security") { SettingsView() }
                    NavigationLink("Notifications and intro sharing") { PreferencesView() }
                    NavigationLink("Connect Kevin") { ChannelsView() }
                    Picker("Theme", selection: $store.theme) { ForEach(["System", "Light", "Dark"], id: \.self) { Text($0) } }
                }
                Section { Button("Sign out", role: .destructive) { dismiss(); store.signedIn = false; store.tab = .dashboard } }
            }
            .modifier(FormLook()).navigationTitle(store.role == .founder ? "Thandi Moyo" : "Amara Lindqvist")
            .toolbar { ToolbarItem(placement: .topBarTrailing) { Button { dismiss() } label: { Image(systemName: "xmark") }.accessibilityLabel("Close") } }
        }
    }
}
struct FormLook: ViewModifier {
    func body(content: Content) -> some View {
        content.font(.ui(16)).scrollContentBackground(.hidden).background(Color.bg).navigationBarTitleDisplayMode(.inline)
    }
}
struct SettingsView: View {
    @State private var twoFactor = true
    @State private var confirming = false
    var body: some View {
        Rows {
            Section("Account") { LabeledContent("Name", value: "Sample user"); LabeledContent("Email", value: "name@example.com") }
            Section("Security") { Button("Change password") {}; Toggle("Two-factor sign-in", isOn: $twoFactor).tint(.brand); Button("Sign out on every device") {} }
            Section { Button("Delete account", role: .destructive) { confirming = true } }
        }.modifier(FormLook()).navigationTitle("Account and security")
            .alert("Delete your account?", isPresented: $confirming) { Button("Delete", role: .destructive) {}; Button("Cancel", role: .cancel) {} } message: { Text("Mockup: nothing is deleted.") }
    }
}
struct PreferencesView: View {
    @Environment(Store.self) private var store
    @State private var on: Set<String> = ["New matches", "Intro requests and answers", "Weekly matches", "Email", "Name", "Public listing"]
    var body: some View {
        Rows {
            Section("Push") { t("New matches"); t("Intro requests and answers"); if store.role == .founder { t("Deck views") } }
            Section("Email") { t("Weekly matches") }
            Section("Shared when an intro is accepted") { t("Name"); t("Email"); t("Phone"); t("LinkedIn") }
            if store.role == .founder { Section("Directory") { t("Public listing") } }
        }.modifier(FormLook()).navigationTitle("Preferences")
    }
    private func t(_ n: String) -> some View { Toggle(n, isOn: Binding(get: { on.contains(n) }, set: { if $0 { on.insert(n) } else { on.remove(n) } })).tint(.brand) }
}
struct PlanView: View {
    var body: some View {
        Rows {
            Section("Subscription") { LabeledContent("Plan", value: "Basic"); LabeledContent("Matches", value: "3 a week"); LabeledContent("Renews", value: "14 January") }
            Section("Invoices") { LabeledContent("14 December", value: "$19.99") }
            Section("Mockup note") { Text("How people upgrade in the app is still open, because of Apple's payment rules.").foregroundStyle(Color.muted) }
        }.modifier(FormLook()).navigationTitle("Plan and invoices")
    }
}
struct NotificationsView: View {
    @Environment(Store.self) private var store
    @Environment(\.dismiss) private var dismiss
    var body: some View {
        Page {
            Text("Notifications").font(.serif(30)).padding(.top, 18)
            ForEach(store.requests) { r in
                Button { dismiss(); DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { store.opened = r } } label: { item("person.badge.plus", "\(r.name) wants to connect", "Today") }.buttonStyle(.plain)
            }
            if store.role == .founder { item("checkmark.circle", "Open Field Fund accepted your intro", "Yesterday"); item("eye", "Harrow & Pine viewed your deck", "Today") }
            else { item("sparkles", "Kevin found 2 new founders", "Today") }
        }
    }
    private func item(_ icon: String, _ text: String, _ when: String) -> some View {
        HStack(spacing: 14) {
            Image(systemName: icon).foregroundStyle(Color.brandText).frame(width: 28)
            VStack(alignment: .leading, spacing: 2) { Text(text).font(.ui(15, "Medium")); Text(when).font(.ui(13)).foregroundStyle(Color.muted) }
        }.frame(minHeight: 44).contentShape(.rect)
    }
}
/// A form whose rows use the card colour.
struct Rows<Content: View>: View {
    @ViewBuilder var content: Content
    var body: some View { Form { Group { content }.listRowBackground(Color.card) } }
}
