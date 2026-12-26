import SwiftUI

// MARK: - Mobile numbers

/// Calling codes and number rules per country, from the same source as the
/// website (libphonenumber), in phones.json.
enum Phones {
    struct Rule: Decodable { let dial, number: String; let prefix, rule: String? }
    static let rules: [String: Rule] = {
        guard let u = Bundle.main.url(forResource: "phones", withExtension: "json"), let d = try? Data(contentsOf: u) else { return [:] }
        return (try? JSONDecoder().decode([String: Rule].self, from: d)) ?? [:]
    }()
    static let countries = Options.countries.filter { rules[$0.code] != nil }
    static var here: String {
        let c = Locale.current.region?.identifier ?? ""
        return rules[c] == nil ? "ZA" : c
    }

    /// The full number, digits only, or nil when it can't be a real one.
    /// "+43 660…" works whichever country is picked.
    static func number(_ typed: String, country: String) -> (country: String, digits: String)? {
        let t = typed.trimmed, digits = t.compactMap(\.wholeNumberValue).map(String.init).joined()
        if t.hasPrefix("+") || t.hasPrefix("00") {
            let all = t.hasPrefix("+") ? digits : String(digits.dropFirst(2))
            for c in [country] + countries.map(\.code) {
                guard let r = rules[c], all.hasPrefix(r.dial), let n = national(String(all.dropFirst(r.dial.count)), r) else { continue }
                return (c, r.dial + n)
            }
            return nil
        }
        guard let r = rules[country], let n = national(digits, r) else { return nil }
        return (country, r.dial + n)
    }

    /// Drops the 0 (or the country's own prefix) people dial at home.
    private static func national(_ s: String, _ r: Rule) -> String? {
        var short = s
        if let p = r.prefix, let e = try? NSRegularExpression(pattern: "^(?:\(p))"),
           let m = e.firstMatch(in: s, range: NSRange(s.startIndex..., in: s)), let range = Range(m.range, in: s) {
            let groups = m.numberOfRanges - 1
            let start = if let rule = r.rule, groups > 0, m.range(at: groups).location != NSNotFound {
                e.replacementString(for: m, in: s, offset: 0, template: rule)
            } else { "" }
            short = start + s[range.upperBound...]
        }
        if fits(short, r) { return short }
        return fits(s, r) ? s : nil
    }
    private static func fits(_ s: String, _ r: Rule) -> Bool { s.range(of: "^(?:\(r.number))$", options: .regularExpression) != nil }
}

struct CountryCodePicker: View {
    @Binding var country: String
    @State private var open = false
    @State private var search = ""
    private var found: [(code: String, name: String)] {
        let s = search.trimmed.lowercased(), dial = s.hasPrefix("+") ? String(s.dropFirst()) : s
        return s.isEmpty ? Phones.countries : Phones.countries.filter {
            $0.name.localizedCaseInsensitiveContains(s) || $0.code.lowercased() == s || (!dial.isEmpty && Phones.rules[$0.code]?.dial.hasPrefix(dial) == true)
        }
    }
    static func flag(_ code: String) -> String { String(String.UnicodeScalarView(code.unicodeScalars.compactMap { Unicode.Scalar(127397 + $0.value) })) }
    private func dial(_ code: String) -> String { "+" + (Phones.rules[code]?.dial ?? "") }

    var body: some View {
        Button { search = ""; open = true } label: {
            HStack(spacing: 6) {
                Text(Self.flag(country)); Text(dial(country)).font(.ui(16, "Medium"))
                Image(systemName: "chevron.down").font(.system(size: 11, weight: .semibold)).foregroundStyle(Color.muted)
            }.fixedSize().modifier(FieldBox())
        }
        .buttonStyle(.plain).accessibilityLabel("Country code: \(country.placeName) \(dial(country))")
        .sheet(isPresented: $open) {
            NavigationStack {
                List(found, id: \.code) { c in
                    Button { country = c.code; open = false } label: {
                        HStack(spacing: 12) {
                            Text(Self.flag(c.code)).accessibilityHidden(true); Text(c.name); Spacer(); Text(dial(c.code)).foregroundStyle(Color.muted)
                        }.contentShape(.rect).frame(minHeight: 36)
                    }
                    .buttonStyle(.plain).listRowBackground(Color.card).accessibilityAddTraits(c.code == country ? .isSelected : [])
                }
                .overlay { if found.isEmpty { Text("No country matches “\(search)”.").foregroundStyle(Color.muted) } }
                .font(.ui(16)).scrollContentBackground(.hidden).background(Color.bg)
                .searchable(text: $search, placement: .navigationBarDrawer(displayMode: .always), prompt: "Search country or code")
                .navigationTitle("Country").navigationBarTitleDisplayMode(.inline)
                .toolbar { ToolbarItem(placement: .topBarTrailing) { Button { open = false } label: { Image(systemName: "xmark") }.accessibilityLabel("Close") } }
            }
        }
    }
}

// MARK: - Passwords

/// Same rules as the server (password_meets_rules in auth.rs), which has the
/// last word.
enum Passwords {
    static let rules: [(label: String, ok: (String) -> Bool)] = [
        ("10+ characters", { $0.unicodeScalars.count >= 10 }),
        ("Not a common password", { !$0.isEmpty && !common($0) }),
    ]
    static func ok(_ p: String) -> Bool { rules.allSatisfy { $0.ok(p) } }

    private static let known: Set<String> = Set("""
        1234567890 0123456789 0987654321 9876543210 12345678910 123456789a a123456789 1234567890a qwertyuiop qwertyuiop1 qwerty1234 qwerty12345 \
        qwerty123456 1q2w3e4r5t 1q2w3e4r5t6y 1qaz2wsx3edc q1w2e3r4t5 zaq12wsxcde3 asdfghjkl1 asdfghjkl; zxcvbnm123 password12 password123 password1234 \
        password12345 password!1 password1! passw0rd123 p@ssw0rd123 p@ssword123 passwordpassword iloveyou12 iloveyou123 iloveyou1234 abcdefghij abcdefghijk \
        abc1234567 abcd123456 abcde12345 abcdef1234 letmein123 welcome123 welcome1234 changeme123 trustno1234 football123 baseball123 superman123 \
        starwars123 sunshine123 princess123 dragon1234 monkey1234 michael123 computer123 internet123 administrator admin12345 admin123456 useruser12 \
        metatron123 metatron1234 kevinkevin kevin12345 qwertyqwerty 1111111111
        """.split(separator: " ").map(String.init))

    private static func common(_ p: String) -> Bool {
        let s = p.lowercased().filter { !$0.isWhitespace }, c = s.unicodeScalars.map { Int($0.value) }
        if known.contains(s) { return true }
        for block in 1...3 where c.count >= block * 3 && c.indices.allSatisfy({ c[$0] == c[$0 % block] }) { return true }
        let steps = zip(c, c.dropFirst())
        if steps.allSatisfy({ $1 - $0 == 1 || ($0 == 57 && $1 == 48) }) || steps.allSatisfy({ $0 - $1 == 1 }) { return true }
        return ["password", "passw0rd", "p@ssw0rd", "qwerty", "letmein", "welcome", "iloveyou"].contains { s.hasPrefix($0) && !s.dropFirst($0.count).contains(where: \.isLetter) }
    }
}

struct PasswordField: View {
    let label: String
    @Binding var text: String
    /// Choosing a password, rather than typing the current one.
    var new = false
    /// Set to true to start typing here.
    var typing: Binding<Bool> = .constant(false)
    /// The keyboard's Go key.
    var onGo: (() -> Void)?
    @State private var shown = false
    init(_ label: String, text: Binding<String>, new: Bool = false, typing: Binding<Bool> = .constant(false), onGo: (() -> Void)? = nil) {
        self.label = label; _text = text; self.new = new; self.typing = typing; self.onGo = onGo
    }
    var body: some View {
        Labeled(label: label) {
            HStack {
                PasswordInput(label: label, text: $text, shown: shown, new: new, typing: typing, onGo: onGo)
                Button { shown.toggle() } label: { Image(systemName: shown ? "eye.slash" : "eye").foregroundStyle(Color.muted).frame(width: 44, height: 44) }
                    .accessibilityLabel(shown ? "Hide password" : "Show password")
            }.padding(.trailing, -10).modifier(FieldBox())
        }
    }
}

/// One field that hides or shows what's typed. Swapping a SecureField for a TextField
/// makes iOS think the form was sent, and it asks to save the password.
private struct PasswordInput: UIViewRepresentable {
    let label: String
    @Binding var text: String
    let shown: Bool, new: Bool
    @Binding var typing: Bool
    let onGo: (() -> Void)?

    func makeUIView(context: Context) -> UITextField {
        let f = UITextField()
        f.font = UIFont(name: "Geist-Regular", size: 16).map { UIFontMetrics(forTextStyle: .body).scaledFont(for: $0) }
        f.adjustsFontForContentSizeCategory = true
        f.textColor = UIColor(Color.ink); f.tintColor = UIColor(Color.brandText)
        f.textContentType = new ? .newPassword : .password
        f.autocapitalizationType = .none; f.autocorrectionType = .no; f.spellCheckingType = .no
        f.returnKeyType = onGo == nil ? .default : .go
        f.isSecureTextEntry = true; f.accessibilityLabel = label
        f.setContentHuggingPriority(.defaultLow, for: .horizontal)
        f.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        f.delegate = context.coordinator
        f.addTarget(context.coordinator, action: #selector(Coordinator.changed), for: .editingChanged)
        return f
    }
    func updateUIView(_ f: UITextField, context: Context) {
        context.coordinator.parent = self
        if f.text != text { f.text = text }
        if f.isSecureTextEntry == shown {
            f.isSecureTextEntry = !shown
            // Hidden again, iOS would clear it at the next key: put it back as if just typed.
            if !shown, f.isFirstResponder, let t = f.text, !t.isEmpty { f.text = ""; f.insertText(t) }
        }
        if typing, !f.isFirstResponder { Task { f.becomeFirstResponder() } }
    }
    func makeCoordinator() -> Coordinator { Coordinator(self) }

    final class Coordinator: NSObject, UITextFieldDelegate {
        var parent: PasswordInput
        init(_ parent: PasswordInput) { self.parent = parent }
        @objc func changed(_ f: UITextField) { let t = f.text ?? ""; if parent.text != t { parent.text = t } }
        func textFieldDidEndEditing(_ f: UITextField) { parent.typing = false }
        func textFieldShouldReturn(_ f: UITextField) -> Bool { f.resignFirstResponder(); parent.onGo?(); return false }
    }
}

struct PasswordRules: View {
    let password: String
    var body: some View {
        HStack(spacing: 16) {
            ForEach(Passwords.rules, id: \.label) { r in
                let ok = r.ok(password)
                Label(r.label, systemImage: ok ? "checkmark" : "circle").font(.ui(13)).foregroundStyle(ok ? Color.ink : .muted)
                    .accessibilityElement(children: .ignore).accessibilityLabel("\(r.label), \(ok ? "done" : "not yet")")
            }
        }
    }
}

/// Six digits from an email.
struct CodeField: View {
    let label: String
    @Binding var code: String
    init(_ label: String, code: Binding<String>) { self.label = label; _code = code }
    var body: some View {
        Labeled(label: label) {
            TextField("000000", text: $code).font(.mono(22)).tracking(6).multilineTextAlignment(.center)
                .keyboardType(.numberPad).textContentType(.oneTimeCode).accessibilityLabel(label).modifier(FieldBox())
                .onChange(of: code) { let clean = String(code.filter(\.isWholeNumber).prefix(6)); if clean != code { code = clean } }
        }
    }
}

// MARK: - Sign-up

/// What you're looking for, then email, number and messaging app, then the
/// emailed code and a password. Ends signed in.
struct SignUpView: View {
    @Environment(Session.self) private var session
    @Environment(\.dismiss) private var dismiss
    private enum Step { case choose, other, noted, details, verify }
    private enum Choice: CaseIterable {
        case founder, investor, other
        var label: String { switch self { case .founder: "Investors for my startup"; case .investor: "Startups to invest in"; case .other: "Something else" } }
        var hint: String { switch self { case .founder: "I'm a founder raising a round"; case .investor: "I'm an investor or angel"; case .other: "Tell Kevin what you're after" } }
    }
    @State private var step = Step.choose
    @State private var choice: Choice?
    @State private var email = ""
    @State private var note = ""
    @State private var country = Phones.here
    @State private var phone = ""
    @State private var linkedin = ""
    @State private var channel = "whatsapp"
    @State private var code = ""
    @State private var password = ""
    @State private var busy = false
    @State private var problem: String?
    @State private var info: String?

    private var emailOK: Bool { email.trimmed.range(of: #"^[^\s@]+@[^\s@]+\.[^\s@]+$"#, options: .regularExpression) != nil }
    private var number: (country: String, digits: String)? { Phones.number(phone, country: country) }
    private var ready: Bool {
        switch step {
        case .choose: choice != nil
        case .other: emailOK && !note.trimmed.isEmpty
        case .noted: true
        case .details: emailOK && number != nil
        case .verify: code.count == 6 && Passwords.ok(password)
        }
    }
    private var action: String {
        switch step { case .choose, .details: "Continue"; case .other: "Keep me posted"; case .noted: "Done"; case .verify: "Create my account" }
    }
    private var count: Int { step == .details ? 2 : step == .verify ? 3 : step == .noted ? 0 : 1 }

    var body: some View {
        NavigationStack {
            Page {
                if count > 0 {
                    HStack(spacing: 6) { ForEach(1...3, id: \.self) { Capsule().fill($0 <= count ? Color.brand : .tint).frame(height: 3) } }
                        .padding(.bottom, 10).accessibilityElement(children: .ignore).accessibilityLabel("Step \(count) of 3")
                }
                Group {
                    switch step {
                    case .choose: choose
                    case .other: other
                    case .noted: title("Thanks, noted."); quiet("We'll email you if Kevin starts doing this. No account was created.")
                    case .details: details
                    case .verify: verify
                    }
                }.disabled(busy)
            }
            .safeAreaInset(edge: .bottom) {
                VStack(spacing: 10) {
                    if let problem { Text(problem).font(.ui(14)).foregroundStyle(Color.danger).multilineTextAlignment(.center) }
                    Button(action: next) { if busy { ProgressView().tint(.white) } else { Text(action) } }.buttonStyle(Pill(wide: true)).disabled(!ready || busy)
                }.padding(.horizontal, 18).padding(.vertical, 10).frame(maxWidth: .infinity).background(Color.bg)
            }
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    if step == .other || step == .details || step == .verify {
                        Button { go(step == .verify ? .details : .choose) } label: { Image(systemName: "chevron.left") }.disabled(busy).accessibilityLabel("Back")
                    }
                }
                ToolbarItem(placement: .principal) { Image("logo").resizable().scaledToFit().frame(height: 30).accessibilityLabel("metatron") }
                ToolbarItem(placement: .topBarTrailing) { Button { dismiss() } label: { Image(systemName: "xmark") }.disabled(busy).accessibilityLabel("Close") }
            }
        }
    }

    private func title(_ s: String) -> some View { Text(s).font(.serif(34)).fixedSize(horizontal: false, vertical: true).accessibilityAddTraits(.isHeader) }
    private func quiet(_ s: String) -> some View { Text(s).foregroundStyle(Color.muted).fixedSize(horizontal: false, vertical: true) }
    private func go(_ s: Step) { problem = nil; info = nil; step = s }

    private func option(_ on: Bool, _ pick: @escaping () -> Void, @ViewBuilder _ label: () -> some View) -> some View {
        Button(action: pick) {
            label().padding(.horizontal, 16).padding(.vertical, 12).frame(maxWidth: .infinity, minHeight: 52)
                .background(on ? Color.brand.opacity(0.12) : .card, in: .rect(cornerRadius: 14))
                .overlay(RoundedRectangle(cornerRadius: 14).stroke(on ? Color.brand : .line)).contentShape(.rect)
        }.buttonStyle(.plain).accessibilityAddTraits(on ? .isSelected : [])
    }

    @ViewBuilder private var choose: some View {
        title("Who are you looking to meet?")
        quiet("Pick one and Kevin takes it from there.")
        VStack(spacing: 10) {
            ForEach(Choice.allCases, id: \.self) { c in
                option(choice == c) { choice = c } _: {
                    VStack(alignment: .leading, spacing: 3) {
                        Text(c.label).font(.ui(16, "Medium")); Text(c.hint).font(.ui(13)).foregroundStyle(Color.muted)
                    }.frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        }
    }

    @ViewBuilder private var emailField: some View { Field("Email address", text: $email, hint: "alex@company.com", kind: .email).textContentType(.emailAddress) }

    @ViewBuilder private var other: some View {
        title("What are you after?")
        quiet("Kevin matches founders with investors today. Tell us what you need and we'll let you know.")
        emailField
        LongField("What you're looking for", text: $note, height: 110)
    }

    @ViewBuilder private var details: some View {
        title("Let's get introduced.")
        emailField
        Labeled(label: "Mobile number") {
            HStack(spacing: 8) {
                CountryCodePicker(country: $country)
                TextField("81 234 5678", text: $phone).keyboardType(.phonePad).textContentType(.telephoneNumber).accessibilityLabel("Mobile number").modifier(FieldBox())
                    // A number typed or filled in with +43 picks Austria.
                    .onChange(of: phone) { if phone.trimmed.hasPrefix("+"), let n = number { country = n.country } }
            }
            if phone.count > 6, number == nil { Text("Not a valid number yet").font(.ui(13)).foregroundStyle(Color.muted) }
        }
        Field("Your LinkedIn · optional", text: $linkedin, hint: "linkedin.com/in/you", kind: .web)
        Labeled(label: "Where should Kevin message you?") {
            HStack(spacing: 8) {
                ForEach(["whatsapp", "telegram"], id: \.self) { c in
                    option(channel == c) { channel = c } _: { Text(c == "whatsapp" ? "WhatsApp" : "Telegram").font(.ui(16, "Medium")) }
                }
            }
            Text(channel == "whatsapp" ? "Kevin only messages you after you message him." : "You'll connect Telegram from your dashboard.").font(.ui(13)).foregroundStyle(Color.muted)
        }
        Text("By continuing, you agree to our [Terms](\(Config.web.absoluteString)/terms) and [Privacy Policy](\(Config.web.absoluteString)/privacy), including that we use what you share to improve matching for everyone.")
            .font(.ui(12)).foregroundStyle(Color.muted)
    }

    @ViewBuilder private var verify: some View {
        title("Check your email.")
        quiet("We sent a 6-digit code to \(email.trimmed).")
        CodeField("Code from the email", code: $code)
        PasswordField("Create a password", text: $password, new: true)
        PasswordRules(password: password)
        HStack {
            Text(info ?? "No email? Check spam, or").foregroundStyle(Color.muted)
            Button(info == nil ? "send a new code" : "Send again", action: resend).font(.ui(15, "Medium")).foregroundStyle(Color.brandText).frame(minHeight: 44)
        }
    }

    private func next() {
        switch step {
        case .choose: go(choice == .other ? .other : .details)
        case .noted: dismiss()
        case .other: work {
            try await API.shared.visitor("/auth/signup/interest", ["email": email.trimmed, "note": note.trimmed])
            go(.noted)
        }
        case .details: work {
            guard let number else { return }
            try await API.shared.visitor("/auth/signup/start", ["email": email.trimmed, "phone": number.digits, "channel": channel,
                "role": choice == .investor ? "investor" : "founder", "linkedin_url": linkedin.trimmed])
            code = ""; go(.verify)
        }
        case .verify: work {
            do { try await session.signUp(email: email.trimmed, code: code, password: password) }
            catch let e as APIError where e.maybeSent || e.status == 404 {
                // The account may exist already, with the answer lost on the way.
                do { try await session.signIn(email: email, password: password) } catch { throw e }
            }
            dismiss()
        }
        }
    }
    private func resend() {
        work { try await API.shared.visitor("/auth/signup/resend", ["email": email.trimmed]); code = ""; info = "We sent a new code." }
    }
    private func work(_ job: @escaping () async throws -> Void) {
        guard !busy else { return }
        busy = true; problem = nil
        Task { do { try await job() } catch { problem = error.localizedDescription }; busy = false }
    }
}

/// The link in the email opens the website, where the new password is set.
struct ForgotView: View {
    @Environment(\.dismiss) private var dismiss
    @State var email: String
    @State private var busy = false
    @State private var sent = false
    @State private var problem: String?
    var body: some View {
        NavigationStack {
            Page {
                if sent {
                    Text("If that email is registered, a reset link is on its way.")
                    Text("Choose a new password there, then sign in here.").foregroundStyle(Color.muted)
                    Button("Back to sign in") { dismiss() }.buttonStyle(Pill(wide: true))
                } else {
                    Field("Email address", text: $email, hint: "you@company.com", kind: .email).disabled(busy)
                    if let problem { Text(problem).font(.ui(14)).foregroundStyle(Color.danger) }
                    Button(action: send) { if busy { ProgressView().tint(.white) } else { Text("Send reset link") } }
                        .buttonStyle(Pill(wide: true)).disabled(busy || !email.contains("@"))
                }
            }
            .navigationTitle("Forgot password").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .topBarTrailing) { Button { dismiss() } label: { Image(systemName: "xmark") }.accessibilityLabel("Close") } }
        }
        .presentationDetents([.medium, .large])
    }
    private func send() {
        busy = true; problem = nil
        Task {
            do { try await API.shared.visitor("/auth/forgot-password", ["email": email.trimmed]); sent = true } catch { problem = error.localizedDescription }
            busy = false
        }
    }
}
