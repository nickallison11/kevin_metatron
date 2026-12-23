import SwiftUI

/// Everything about the account, from the button at the top right.
struct AccountView: View {
    @Environment(Session.self) private var session
    @Environment(\.dismiss) private var dismiss
    @AppStorage("theme") private var theme = "System"
    @State private var edit: Edit?
    private enum Edit: Identifiable { case name, email; var id: Self { self } }

    var body: some View {
        NavigationStack {
            Rows {
                if let me = session.me {
                    Section {
                        row("Name", me.name == me.email ? "Not set" : me.name) { edit = .name }
                        row("Email", me.email) { edit = .email }
                    }
                    Section {
                        NavigationLink { PlanView(me: me) } label: { LabeledContent("Plan", value: me.plan) }
                        NavigationLink { KevinOnView() } label: { LabeledContent("Kevin also on", value: me.messagingApp ?? "Email") }
                    }
                    Section {
                        NavigationLink("Security") { SecurityView() }
                        NavigationLink("Notifications") { NotificationsView() }
                        NavigationLink("Intro sharing") { SharingView() }
                        if me.kind == .founder { NavigationLink("Public listing") { ListingView() } }
                        Picker("Theme", selection: $theme) { ForEach(["System", "Light", "Dark"], id: \.self) { Text($0) } }
                    }
                }
                Section { Button("Sign out", role: .destructive) { dismiss(); Task { await session.signOut() } } }
                Section { NavigationLink { DeleteAccountView() } label: { Text("Delete account").foregroundStyle(Color.danger) } }
            }
            .settings(session.me?.name ?? "Account")
            .toolbar { ToolbarItem(placement: .topBarTrailing) { Button { dismiss() } label: { Image(systemName: "xmark") }.accessibilityLabel("Close") } }
            .sheet(item: $edit) { e in if let me = session.me { switch e { case .name: NameEditor(me: me); case .email: EmailEditor() } } }
        }
        .task { await session.refresh() }
    }

    private func row(_ label: String, _ value: String, _ change: @escaping () -> Void) -> some View {
        Button(action: change) {
            HStack(spacing: 12) {
                LabeledContent(label, value: value).lineLimit(1)
                Image(systemName: "pencil").font(.system(size: 14)).foregroundStyle(Color.muted)
            }.contentShape(.rect)
        }.buttonStyle(.plain).accessibilityLabel("\(label), \(value)").accessibilityHint("Change")
    }
}

extension View {
    func settings(_ title: String) -> some View {
        font(.ui(16)).scrollContentBackground(.hidden).background(Color.bg).navigationTitle(title).navigationBarTitleDisplayMode(.inline)
    }
}

private struct Problem: View {
    let text: String?
    init(_ text: String?) { self.text = text }
    var body: some View { if let text { Text(text).font(.ui(14)).foregroundStyle(Color.danger) } }
}

struct NameEditor: View {
    @Environment(Session.self) private var session
    @Environment(Book.self) private var book
    @State private var first: String
    @State private var last: String
    init(me: Me) { _first = State(initialValue: me.firstName ?? ""); _last = State(initialValue: me.lastName ?? "") }
    var body: some View {
        EditSheet(title: "Name") {
            try await book.request { try await API.shared.run("PUT", "/auth/profile", ["first_name": first, "last_name": last]) }
            await session.refresh()
        } content: {
            Field("First name", text: $first).textContentType(.givenName)
            Field("Last name", text: $last).textContentType(.familyName)
        }
    }
}

struct EmailEditor: View {
    @Environment(Session.self) private var session
    @Environment(Book.self) private var book
    @State private var email = ""
    @State private var password = ""
    @State private var code = ""
    @State private var sent = false
    var body: some View {
        EditSheet(title: "Change email", action: sent ? "Confirm" : "Send code", ready: sent ? code.count == 6 : email.contains("@") && !password.isEmpty, last: sent) {
            if sent {
                try await book.request { try await API.shared.run("PUT", "/auth/change-email/confirm", ["code": code]) }
                await session.refresh()
            } else {
                try await book.request { try await API.shared.changeEmail(to: email.trimmed, password: password) }
                sent = true
            }
        } content: {
            if sent {
                CodeField("Code sent to \(email.trimmed)", code: $code)
                Button("Use another email") { sent = false; code = "" }.foregroundStyle(Color.brandText).frame(minHeight: 44)
            } else {
                Field("New email", text: $email, kind: .email)
                PasswordField("Current password", text: $password)
            }
        }
    }
}

// MARK: - Kevin on WhatsApp or Telegram

enum KevinLink {
    private struct Code: Decodable { let code: String }
    /// The chat with a one-time code ready to send, so the number or account
    /// that gets linked is always the user's own.
    static func make(_ app: String, hello: String = "") async throws -> URL {
        let telegram = app == "Telegram"
        let code: Code = try await API.shared.post(telegram ? "/auth/telegram/link-token" : "/auth/whatsapp/link-code")
        var u = URLComponents(string: telegram ? Config.telegram : Config.whatsapp)!
        u.queryItems = [telegram ? .init(name: "start", value: code.code) : .init(name: "text", value: "\(hello)Link my metatron account: \(code.code)")]
        return u.url!
    }
}

/// An account uses WhatsApp or Telegram, never both: linking one disconnects
/// the other, so switching asks first.
struct KevinOnView: View {
    @Environment(Session.self) private var session
    @Environment(Book.self) private var book
    @Environment(\.scenePhase) private var phase
    @State private var asking: String?
    @State private var waiting: String?
    @State private var link: URL?
    @State private var problem: String?
    private var current: String? { session.me?.messagingApp }

    var body: some View {
        Rows {
            Section {
                ForEach(["WhatsApp", "Telegram"], id: \.self) { app in
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(app)
                            if app == current { Text("Connected").font(.ui(13)).foregroundStyle(Color.good) }
                        }
                        Spacer()
                        if app == current { Link("Message", destination: URL(string: app == "Telegram" ? Config.telegram : Config.whatsapp)!) }
                        else if app == waiting { Button("Cancel") { waiting = nil } }
                        else { Button(current == nil ? "Connect" : "Switch") { if current == nil { start(app) } else { asking = app } } }
                    }.buttonStyle(.borderless).frame(minHeight: 44)
                }
            }
            if let waiting {
                Section {
                    if let link {
                        Text(waiting == "Telegram" ? "Open Kevin on Telegram and press Start." : "Open WhatsApp and send the message as it is.")
                        Link("Open \(waiting)", destination: link).font(.ui(16, "SemiBold"))
                        HStack(spacing: 10) { ProgressView(); Text("Waiting for your message…").foregroundStyle(Color.muted) }
                    } else if problem == nil { ProgressView() }
                    Problem(problem)
                }
            }
            if let me = session.me {
                Section { Link("Use Kevin in your own AI", destination: Config.web.appending(path: (me.kind == .founder ? "startup" : me.kind == .investor ? "investor" : "connector") + "/kevin")) }
            }
        }
        .settings("Kevin also on")
        .alert("Switch to \(asking ?? "")?", isPresented: Binding { asking != nil } set: { if !$0 { asking = nil } }, presenting: asking) { app in
            Button("Switch") { start(app) }
            Button("Cancel", role: .cancel) {}
        } message: { _ in Text("This disconnects \(current ?? "") from your account.") }
        // Until the message has arrived, or the code runs out.
        .task(id: "\(waiting ?? "") \(phase)") {
            guard phase == .active, waiting != nil else { return }
            for _ in 0..<300 {
                await session.refresh()
                if current == waiting { waiting = nil; return }
                do { try await Task.sleep(for: .seconds(3)) } catch { return }
            }
            waiting = nil
        }
    }
    private func start(_ app: String) {
        waiting = app; link = nil; problem = nil
        Task {
            do { let u = try await book.request { try await KevinLink.make(app) }; if waiting == app { link = u } }
            catch { problem = error.localizedDescription }
        }
    }
}

// MARK: - Security

struct SecurityView: View {
    @Environment(Session.self) private var session
    @Environment(Book.self) private var book
    @State private var password = false
    @State private var job: TwoFactorView.Job?
    @State private var asking = false
    @State private var note: String?
    @State private var problem: String?
    var body: some View {
        Rows {
            Section {
                Button("Change password") { note = nil; password = true }
            } footer: { if let note { Text(note) } }
            if let me = session.me {
                Section {
                    LabeledContent("Two-factor sign-in", value: me.totpEnabled ? "On" : "Off")
                    if me.totpEnabled {
                        LabeledContent("Backup codes left", value: "\(me.backupCodesRemaining)")
                        Button("New backup codes") { job = .newCodes }
                        Button("Turn off", role: .destructive) { job = .turnOff }
                    } else { Button("Set up") { job = .setUp } }
                } footer: { if !me.totpEnabled { Text("Asks for a code from your authenticator app when you sign in.") } }
            }
            Section {
                Button("Sign out on every device", role: .destructive) { asking = true }
                Problem(problem)
            }
        }
        .settings("Security")
        .sheet(isPresented: $password) { PasswordEditor { note = "Password updated. Other devices are signed out." } }
        .sheet(item: $job) { TwoFactorView(job: $0) }
        .alert("Sign out on every device?", isPresented: $asking) {
            Button("Sign out", role: .destructive) {
                problem = nil
                Task {
                    do { try await book.request { try await API.shared.run("POST", "/auth/logout-all") }; await session.signOut() }
                    catch { problem = error.localizedDescription }
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: { Text("This phone is signed out too.") }
    }
}

struct PasswordEditor: View {
    @Environment(Book.self) private var book
    let done: () -> Void
    @State private var current = ""
    @State private var new = ""
    var body: some View {
        EditSheet(title: "Change password", ready: !current.isEmpty && Passwords.ok(new)) {
            try await book.request { try await API.shared.changePassword(current, to: new) }
            done()
        } content: {
            PasswordField("Current password", text: $current)
            PasswordField("New password", text: $new, new: true)
            PasswordRules(password: new)
        }
    }
}

/// Setting up two-factor, new backup codes, or turning it off.
struct TwoFactorView: View {
    enum Job: Identifiable { case setUp, newCodes, turnOff; var id: Self { self } }
    private struct Setup: Decodable { let otpauthUri, secret: String }
    private struct Codes: Decodable { let backupCodes: [String] }
    @Environment(Session.self) private var session
    @Environment(Book.self) private var book
    @Environment(\.dismiss) private var dismiss
    let job: Job
    @State private var setup: Setup?
    @State private var code = ""
    @State private var codes: [String]?
    @State private var saved = false
    @State private var copied = false
    @State private var busy = false
    @State private var problem: String?

    private var title: String {
        if codes != nil { return "Backup codes" }
        return switch job { case .setUp: "Two-factor sign-in"; case .newCodes: "New backup codes"; case .turnOff: "Turn off two-factor" }
    }
    private var typed: String { code.filter { $0.isLetter || $0.isNumber } }
    private var ready: Bool { (typed.count == 6 && typed.allSatisfy(\.isNumber)) || (job != .setUp && typed.count == 10) }

    var body: some View {
        NavigationStack {
            Page {
                if let codes { list(codes) } else if job == .setUp, setup == nil {
                    if let problem {
                        Text(problem).foregroundStyle(Color.muted)
                        Button("Try again") { Task { await prepare() } }.buttonStyle(Pill(primary: false))
                    } else { Loader().padding(.top, 60) }
                } else { ask }
            }
            .navigationTitle(title).navigationBarTitleDisplayMode(.inline)
            .toolbar { if codes == nil { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.disabled(busy) } } }
        }
        // Backup codes are shown only once.
        .interactiveDismissDisabled(busy || codes != nil)
        .task { if job == .setUp { await prepare() } }
    }

    @ViewBuilder private var ask: some View {
        if let setup {
            Text("Add metatron to your authenticator app, then enter the 6-digit code it shows.")
            if let u = URL(string: setup.otpauthUri) { Link("Open authenticator app", destination: u).buttonStyle(Pill(primary: false, wide: true)) }
            Labeled(label: "Or enter this key in the app") {
                Text(setup.secret.grouped).font(.mono(15)).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                Button(copied ? "Copied" : "Copy key") { copy(setup.secret) }.foregroundStyle(Color.brandText).frame(minHeight: 44)
            }
        }
        if job == .newCodes { Text("You'll get 10 new codes. Your current backup codes will stop working.").foregroundStyle(Color.muted) }
        Labeled(label: job == .setUp ? "6-digit code" : "6-digit code, or a backup code") {
            TextField("", text: $code).font(.mono(18)).keyboardType(job == .setUp ? .numberPad : .asciiCapable).textContentType(.oneTimeCode)
                .textInputAutocapitalization(.never).autocorrectionDisabled().accessibilityLabel("Code").modifier(FieldBox())
        }
        Problem(problem)
        Button(action: send) {
            if busy { ProgressView().tint(.white) } else { Text(job == .setUp ? "Turn on" : job == .newCodes ? "Get new codes" : "Turn off") }
        }.buttonStyle(Pill(wide: true)).disabled(!ready || busy)
    }

    @ViewBuilder private func list(_ codes: [String]) -> some View {
        Text("If you lose your phone, each code signs you in once. This is the only time they're shown.")
        Card {
            LazyVGrid(columns: [GridItem(), GridItem()], alignment: .leading, spacing: 10) { ForEach(codes, id: \.self) { Text($0).font(.mono(15)) } }.textSelection(.enabled)
        }
        HStack {
            Button(copied ? "Copied" : "Copy") { copy(text(codes)) }.buttonStyle(Pill(primary: false, wide: true))
            ShareLink(item: text(codes)) { Text("Save or share") }.buttonStyle(Pill(primary: false, wide: true))
        }
        Toggle("I've saved these codes", isOn: $saved).tint(.brand).frame(minHeight: 44)
        Button("Done") { dismiss() }.buttonStyle(Pill(wide: true)).disabled(!saved)
    }

    private func text(_ codes: [String]) -> String {
        "metatron two-factor backup codes\nAccount: \(session.me?.email ?? "")\n\nEach code signs you in once if you can't use your authenticator app.\n\n" + codes.joined(separator: "\n") + "\n"
    }
    /// Gone from the clipboard after ten minutes, and not sent to other devices.
    private func copy(_ s: String) {
        UIPasteboard.general.setItems([["public.utf8-plain-text": s]], options: [.expirationDate: Date.now.addingTimeInterval(600), .localOnly: true])
        copied = true
    }
    private func prepare() async {
        problem = nil
        do { setup = try await book.request { try await API.shared.post("/auth/2fa/setup") } }
        catch is CancellationError {} catch { problem = error.localizedDescription }
    }
    private func send() {
        busy = true; problem = nil
        Task {
            do {
                switch job {
                case .turnOff: try await book.request { try await API.shared.run("DELETE", "/auth/2fa", ["code": code]) }
                default:
                    let c: Codes = try await book.request { try await API.shared.post(job == .setUp ? "/auth/2fa/confirm" : "/auth/2fa/backup-codes", ["code": code]) }
                    copied = false; codes = c.backupCodes
                }
                await session.refresh()
                if job == .turnOff { dismiss() }
            } catch let e as APIError where e.status == 400 { problem = "That code isn't right. Try the newest one." }
            catch { problem = error.localizedDescription }
            busy = false
        }
    }
}
extension String {
    /// ABCD EFGH IJKL
    var grouped: String { enumerated().map { $0 > 0 && $0 % 4 == 0 ? " \($1)" : "\($1)" }.joined() }
}

// MARK: - Switches

/// Switches that save as they change, and go back when saving fails.
struct Switches<Value: Codable & Equatable & Sendable, Content: View>: View {
    @Environment(Book.self) private var book
    let title: String, read: String, write: String
    @ViewBuilder let content: (Binding<Value>) -> Content
    @State private var value: Value?
    /// What the server has.
    @State private var saved: Value?
    @State private var saving = false
    @State private var problem: String?
    var body: some View {
        Group {
            if let value {
                Rows {
                    content(Binding { value } set: { change(to: $0) })
                    if problem != nil { Section { Problem(problem) } }
                }.tint(.brand)
            } else { Page { Waiting(problem: problem, retry: load) } }
        }
        .settings(title).task { if value == nil { await load() } }
    }
    private func load() async {
        problem = nil
        do { saved = try await book.request { try await API.shared.get(read) }; value = saved }
        catch is CancellationError {} catch { problem = error.localizedDescription }
    }
    /// Switches stay live while saving; the newest state is saved last.
    private func change(to new: Value) {
        value = new; problem = nil
        guard !saving else { return }
        saving = true
        Task {
            while let v = value, v != saved {
                do { try await book.request { try await API.shared.run("PUT", write, v) }; saved = v }
                catch { value = saved; problem = error.localizedDescription }
            }
            saving = false
        }
    }
}

struct NotificationsView: View {
    private struct Emails: Codable, Equatable { var weeklyMatches, unsubscribedAll: Bool }
    private let path = "/subscriptions/email-preferences"
    var body: some View {
        Switches(title: "Notifications", read: path, write: path) { (e: Binding<Emails>) in
            Section {
                Toggle("Weekly matches email", isOn: Binding { e.wrappedValue.weeklyMatches && !e.wrappedValue.unsubscribedAll } set: { e.wrappedValue.weeklyMatches = $0 })
                    .disabled(e.wrappedValue.unsubscribedAll)
            } footer: { Text("Every Tuesday") }
            Section { Toggle("Unsubscribe from all emails", isOn: e.unsubscribedAll) } footer: { Text("Receipts and security emails still send.") }
        }
    }
}

struct ListingView: View {
    private struct Listing: Codable, Equatable { var isPubliclyListed: Bool }
    var body: some View {
        Switches(title: "Public listing", read: "/profile", write: "/profile/public-listing") { (l: Binding<Listing>) in
            Section { Toggle("Show my startup in Browse", isOn: l.isPubliclyListed) } footer: { Text("Investors and the public can find you and leave reviews.") }
        }
    }
}

/// What the other side gets when an intro is accepted.
struct SharingView: View {
    @Environment(Session.self) private var session
    private struct Sharing: Codable, Equatable {
        var shareName, shareEmail, sharePhone, shareLinkedin: Bool
        var phone, linkedinUrl, orgName: String?
    }
    var body: some View {
        let path = "/auth/intro-sharing", me = session.me
        let name = [me?.firstName, me?.lastName].compactMap(\.filled).joined(separator: " ")
        Switches(title: "Intro sharing", read: path, write: path) { (s: Binding<Sharing>) in
            let v = s.wrappedValue
            // Email or phone always stays on.
            let phoneOn = v.phone.filled != nil && v.sharePhone
            Section {
                LabeledContent { Text("Always") } label: { label(me?.kind == .founder ? "Startup name" : "Firm name", v.orgName) }
                line("Your name", name.nonEmpty, s.shareName)
                line("Email", me?.email, s.shareEmail, locked: v.shareEmail && !phoneOn, why: v.phone.filled == nil ? nil : "Share your phone to hide it")
                line("Phone", v.phone.filled.map { "+" + $0.filter(\.isNumber) }, s.sharePhone, locked: phoneOn && !v.shareEmail, why: "Share your email to hide it")
                line("LinkedIn", v.linkedinUrl, s.shareLinkedin)
            } footer: { Text("Kevin sends this when you accept an intro. Email or phone always stays on.") }
        }
    }
    private func label(_ title: String, _ value: String?, _ why: String? = nil) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title)
            Text(value.filled ?? "Not added").font(.ui(13)).foregroundStyle(Color.muted).lineLimit(1)
            if let why { Text(why).font(.ui(13)).foregroundStyle(Color.muted) }
        }
    }
    private func line(_ title: String, _ value: String?, _ on: Binding<Bool>, locked: Bool = false, why: String? = nil) -> some View {
        Toggle(isOn: Binding { value.filled != nil && on.wrappedValue } set: { on.wrappedValue = $0 }) { label(title, value, locked ? why : nil) }
            .disabled(value.filled == nil || locked)
    }
}

// MARK: - Delete

struct DeleteAccountView: View {
    @Environment(Session.self) private var session
    @Environment(Book.self) private var book
    @State private var typed = ""
    @State private var busy = false
    @State private var problem: String?
    var body: some View {
        Rows {
            Section {
                Text("This removes your profile, \(session.me?.kind == .founder ? "pitch, " : "")matches, calls and messages. It can't be undone.")
                if let me = session.me, me.isBasic || me.isPro { Text("Cancel your \(me.plan) plan first. Deleting your account doesn't stop its payments.").foregroundStyle(Color.danger) }
                TextField("Type DELETE", text: $typed).textInputAutocapitalization(.characters).autocorrectionDisabled().accessibilityLabel("Type DELETE")
                Button(role: .destructive, action: delete) { if busy { ProgressView() } else { Text("Delete account") } }.disabled(typed.trimmed != "DELETE" || busy)
                Problem(problem)
            }
        }
        .settings("Delete account").navigationBarBackButtonHidden(busy).interactiveDismissDisabled(busy)
    }
    private func delete() {
        busy = true; problem = nil
        Task {
            do { try await book.request { try await API.shared.run("DELETE", "/auth/account") }; await session.signOut() }
            catch { problem = error.localizedDescription }
            busy = false
        }
    }
}
