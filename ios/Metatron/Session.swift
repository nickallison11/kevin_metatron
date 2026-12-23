import SwiftUI

/// Who is signed in.
@MainActor @Observable final class Session {
    enum Phase: Equatable { case starting, unreachable, signedOut, signedIn(Me) }
    private(set) var phase: Phase = .starting
    /// Set while a sign-in waits for its two-factor code.
    var partial: String?
    /// Just signed up: start on the dashboard, with the first steps.
    private(set) var isNew = false

    var me: Me? { if case .signedIn(let me) = phase { me } else { nil } }

    init() {
        // The Keychain outlives a deleted app: a new install starts signed out.
        if !UserDefaults.standard.bool(forKey: "installed") {
            Keychain.delete()
            UserDefaults.standard.set(true, forKey: "installed")
        }
    }

    func start() async {
        guard await API.shared.hasSession else { phase = .signedOut; return }
        phase = .starting
        await load()
    }

    private func load() async {
        do { phase = .signedIn(try await API.shared.get("/auth/me")) }
        catch let e as APIError where e.status == 401 { phase = .signedOut }
        catch { phase = .unreachable }
    }

    /// The account may have changed (a messaging app was linked).
    func refresh() async {
        if me != nil, let fresh: Me = try? await API.shared.get("/auth/me"), me?.id == fresh.id { phase = .signedIn(fresh) }
    }

    func signIn(email: String, password: String) async throws {
        let a = try await API.shared.signIn(email: email.trimmingCharacters(in: .whitespacesAndNewlines), password: password)
        if a.requires2fa == true { partial = a.partialToken } else { await load() }
    }
    func signIn(code: String) async throws {
        guard let partial else { return }
        _ = try await API.shared.signIn(code: code.trimmingCharacters(in: .whitespacesAndNewlines), partial: partial)
        self.partial = nil
        await load()
    }

    func signUp(email: String, code: String, password: String) async throws {
        _ = try await API.shared.signUp(email: email, code: code, password: password)
        isNew = true
        await load()
    }

    func signOut() async {
        phase = .signedOut; isNew = false
        await API.shared.signOut()
    }
    /// A request came back 401 even after a refresh.
    func expired() { phase = .signedOut }
}

struct SignInView: View {
    @Environment(Session.self) private var session
    @State private var email = ""
    @State private var password = ""
    @State private var code = ""
    @State private var busy = false
    @State private var error: String?
    @State private var forgot = false
    @State private var signUp = false
    @FocusState private var focus: Field?
    private enum Field { case email, password, code }
    private var asksCode: Bool { session.partial != nil }
    private var ready: Bool { asksCode ? code.count >= 6 : email.contains("@") && !password.isEmpty }

    var body: some View {
        Page {
            Image("logo").resizable().scaledToFit().frame(height: 52).accessibilityLabel("metatron").padding(.top, 24).padding(.bottom, 36)
            (Text("Good to ").font(.serif(44)) + Text("see you.").font(.serif(44, italic: true)).foregroundStyle(Color.steel))
                .fixedSize(horizontal: false, vertical: true).padding(.bottom, 8)
            if asksCode {
                box("Code from your authenticator app, or a backup code") {
                    TextField("123456", text: $code).textContentType(.oneTimeCode).keyboardType(.asciiCapable)
                        .textInputAutocapitalization(.never).autocorrectionDisabled().focused($focus, equals: .code)
                        .accessibilityLabel("Code")
                }
            } else {
                box("Email address") {
                    TextField("you@company.com", text: $email).textContentType(.username).keyboardType(.emailAddress)
                        .textInputAutocapitalization(.never).autocorrectionDisabled().submitLabel(.next)
                        .focused($focus, equals: .email).onSubmit { focus = .password }.accessibilityLabel("Email address")
                }
                box("Password") {
                    SecureField("", text: $password).textContentType(.password).submitLabel(.go)
                        .focused($focus, equals: .password).onSubmit(submit).accessibilityLabel("Password")
                }
            }
            if let error { Text(error).font(.ui(14)).foregroundStyle(Color.danger) }
            Button(action: submit) { if busy { ProgressView().tint(.white) } else { Text("Sign in") } }
                .buttonStyle(Pill(wide: true)).disabled(!ready || busy).padding(.top, 6)
            if asksCode {
                Button("Use another account") { session.partial = nil; code = ""; error = nil }.frame(maxWidth: .infinity, minHeight: 44)
            } else {
                HStack {
                    Button("Forgot password?") { forgot = true }
                    Spacer()
                    Button("Create account") { signUp = true }
                }.font(.ui(15, "Medium")).foregroundStyle(Color.brandText).frame(minHeight: 44)
            }
        }
        .font(.ui(16))
        .sheet(isPresented: $forgot) { ForgotView(email: email) }
        .fullScreenCover(isPresented: $signUp) { SignUpView() }
    }

    private func box(_ label: String, @ViewBuilder _ field: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(label).font(.ui(14, "Medium"))
            field().modifier(FieldBox())
        }
    }

    private func submit() {
        guard ready, !busy else { return }
        busy = true; error = nil
        Task {
            do {
                if asksCode { try await session.signIn(code: code) }
                else { try await session.signIn(email: email, password: password); if asksCode { password = ""; focus = .code } }
            } catch let e as APIError where e.status == 401 && !asksCode { error = "That email and password don't match." }
            catch let e as APIError where e.status == 401 { session.partial = nil; code = ""; error = "That took too long. Please sign in again." }
            catch let e as APIError where e.status == 400 && asksCode { error = "That code isn't right. Try the newest one." }
            catch let e as APIError where e.message == "account suspended" { error = "This account is suspended. Write to hello@metatron.id." }
            catch { self.error = error.localizedDescription }
            busy = false
        }
    }
}
