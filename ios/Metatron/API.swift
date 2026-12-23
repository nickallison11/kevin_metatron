import Foundation
import Security

enum Config {
    /// The dev backend and site until the app is released.
    static let api: URL = {
        #if DEBUG
        if let s = ProcessInfo.processInfo.environment["METATRON_API"], let u = URL(string: s) { return u }
        #endif
        return URL(string: "https://dev-api.metatron.id")!
    }()
    static let web = URL(string: "https://dev.metatron.id")!
    // Kevin's dev number and bot (lib/kevinChannels.ts has the live ones).
    static let whatsapp = "https://wa.me/27818621473"
    static let telegram = "https://t.me/Kevinmetatron_dev_bot"
}

/// status 0: no answer from the server.
struct APIError: LocalizedError {
    let status: Int
    let message: String
    /// No answer, but the server may have received the request.
    var maybeSent = false
    var errorDescription: String? { message }
    static let offline = APIError(status: 0, message: "Can't reach metatron. Check your connection.")
    static let signedOut = APIError(status: 401, message: "Please sign in again.")
}

struct Me: Decodable, Equatable {
    let id: UUID
    let email: String
    let role: String
    let isBasic, isPro: Bool
    let firstName, lastName, telegramId, whatsappNumber: String?
    /// App picked at sign-up; nil for older accounts.
    let preferredChannel: String?
    let channelConnectedAt: Date?
    let totpEnabled: Bool
    let backupCodesRemaining: Int

    var kind: Role { role == "INVESTOR" ? .investor : role == "STARTUP" ? .founder : .connector }
    var name: String {
        let n = [firstName, lastName].compactMap { $0?.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }.joined(separator: " ")
        return n.isEmpty ? email : n
    }
    /// Kevin can reach them on WhatsApp or Telegram.
    var connected: Bool { channelConnectedAt != nil && messagingApp != nil }
    var plan: String { isPro ? "Pro" : isBasic ? "Basic" : "Free" }
    /// The one messaging app linked to the account.
    var messagingApp: String? {
        if !(telegramId ?? "").isEmpty { return "Telegram" }
        return (whatsappNumber ?? "").isEmpty ? nil : "WhatsApp"
    }
}

struct LoginAnswer: Decodable {
    let token, refreshToken, partialToken: String?
    let requires2fa: Bool?
    /// The decoder turns "requires_2fa" into "requires2Fa".
    enum CodingKeys: String, CodingKey { case token, refreshToken, partialToken, requires2fa = "requires2Fa" }
}

/// Talks to the backend. Access tokens last 20 minutes and stay in memory;
/// the refresh token is single-use and lives in the Keychain.
actor API {
    static let shared = API()
    private let session: URLSession = {
        let c = URLSessionConfiguration.ephemeral
        c.httpCookieStorage = nil
        c.httpShouldSetCookies = false
        c.urlCache = nil
        c.timeoutIntervalForRequest = 150 // Kevin can take a while.
        return URLSession(configuration: c)
    }()
    private var access: String?
    private var refreshing: Task<String, Error>?

    var hasSession: Bool { Keychain.read() != nil }

    func signIn(email: String, password: String) async throws -> LoginAnswer {
        try keep(await send("POST", "/auth/login", ["email": email, "password": password], token: nil))
    }
    func signIn(code: String, partial: String) async throws -> LoginAnswer {
        try keep(await send("POST", "/auth/2fa/login", ["code": code, "partial_token": partial], token: nil))
    }
    func signUp(email: String, code: String, password: String) async throws -> LoginAnswer {
        try keep(await send("POST", "/auth/signup/verify", ["email": email, "code": code, "password": password], token: nil))
    }
    /// A request from someone who isn't signed in.
    func visitor(_ path: String, _ body: [String: String]) async throws { _ = try await raw("POST", path, Payload(json: body), token: nil) }

    /// Signs out the other devices; this one gets new tokens.
    func changePassword(_ current: String, to new: String) async throws {
        _ = try keep(Self.read(await confirmed("/auth/change-password", ["current_password": current, "new_password": new])))
    }
    func changeEmail(to new: String, password: String) async throws {
        _ = try await confirmed("/auth/change-email", ["current_password": password, "new_email": new])
    }
    /// Here a 401 means the typed password is wrong, not that the sign-in
    /// ended, so the token is checked first.
    private func confirmed(_ path: String, _ body: [String: String]) async throws -> Data {
        let _: Data = try await authed("GET", "/auth/me", nil)
        do { return try await raw("PUT", path, Payload(json: body), token: access) }
        catch let e as APIError where e.status == 401 { throw APIError(status: 403, message: "That's not your current password.") }
    }
    private func keep(_ a: LoginAnswer) throws -> LoginAnswer {
        if let t = a.token, let r = a.refreshToken { try Keychain.write(r); access = t }
        return a
    }

    func signOut() async {
        let token = Keychain.read()
        refreshing?.cancel(); refreshing = nil
        access = nil; Keychain.delete()
        if let token { _ = try? await raw("POST", "/auth/logout", Payload(json: ["refresh_token": token]), token: nil) }
    }

    func get<T: Decodable>(_ path: String) async throws -> T { try await authed("GET", path, nil) }
    func post<T: Decodable>(_ path: String, _ body: Body? = nil) async throws -> T { try await authed("POST", path, body.map(Payload.init(json:))) }
    func put<T: Decodable>(_ path: String, _ body: Body) async throws -> T { try await authed("PUT", path, Payload(json: body)) }
    func patch<T: Decodable>(_ path: String, _ body: Body) async throws -> T { try await authed("PATCH", path, Payload(json: body)) }
    /// A request whose answer doesn't matter.
    func run(_ method: String, _ path: String, _ body: Body? = nil) async throws { _ = try await authed(method, path, body.map(Payload.init(json:))) as Data }
    /// Sends a file. Kevin may read it before the answer comes.
    func upload<T: Decodable>(_ path: String, _ file: Upload) async throws -> T { try await authed("POST", path, Payload(file: file), timeout: 300) }

    typealias Body = any Encodable & Sendable
    struct Upload: Sendable { let name, type: String; let data: Data }

    private struct Payload: Sendable {
        let data: Data, type: String
        init(json: Body) throws {
            let e = JSONEncoder()
            e.keyEncodingStrategy = .convertToSnakeCase
            data = try e.encode(json); type = "application/json"
        }
        init(file: Upload) {
            let edge = "metatron-\(UUID().uuidString)"
            let name = file.name.filter { !"\"\\\r\n".contains($0) }
            var d = Data("--\(edge)\r\nContent-Disposition: form-data; name=\"file\"; filename=\"\(name)\"\r\nContent-Type: \(file.type)\r\n\r\n".utf8)
            d.append(file.data); d.append(Data("\r\n--\(edge)--\r\n".utf8))
            data = d; type = "multipart/form-data; boundary=\(edge)"
        }
    }

    private func authed<T: Decodable>(_ method: String, _ path: String, _ body: Payload?, timeout: Double? = nil) async throws -> T {
        try Self.read(await authed(method, path, body, timeout: timeout))
    }
    private func authed(_ method: String, _ path: String, _ body: Payload?, timeout: Double? = nil) async throws -> Data {
        let token = if let access { access } else { try await refresh() }
        do { return try await raw(method, path, body, token: token, timeout: timeout) }
        catch let e as APIError where e.status == 401 {
            if access == token { access = nil }
            let fresh = if let access { access } else { try await refresh() }
            return try await raw(method, path, body, token: fresh, timeout: timeout)
        }
    }

    /// One refresh at a time: a second one with the same token would look
    /// like theft to the server and sign out every device.
    private func refresh() async throws -> String {
        if let refreshing { return try await refreshing.value }
        let task = Task { try await self.rotate() }
        refreshing = task
        defer { refreshing = nil }
        return try await task.value
    }

    private func rotate() async throws -> String {
        guard let old = Keychain.read() else { throw APIError.signedOut }
        var tries = 0
        while true {
            do {
                let a: LoginAnswer = try await send("POST", "/auth/refresh", ["refresh_token": old], token: nil, timeout: 8)
                // Signed out while this was running: don't bring it back.
                guard Keychain.read() == old, let t = a.token else { throw APIError.signedOut }
                if let r = a.refreshToken { try Keychain.write(r) }
                access = t
                return t
            } catch let e as APIError where e.status == 401 {
                if Keychain.read() == old { access = nil; Keychain.delete() }
                throw APIError.signedOut
            } catch let e as APIError where e.status == 0 && tries < 2 {
                // The answer may have been lost; the server takes the old
                // token again for 30 seconds.
                tries += 1
                try await Task.sleep(for: .seconds(1))
            }
        }
    }

    private func send<T: Decodable>(_ method: String, _ path: String, _ body: [String: String]?, token: String?, timeout: Double? = nil) async throws -> T {
        try Self.read(await raw(method, path, body.map(Payload.init(json:)), token: token, timeout: timeout))
    }
    private static func read<T: Decodable>(_ data: Data) throws -> T {
        do { return try decoder.decode(T.self, from: data) }
        catch { throw APIError(status: 500, message: "metatron sent something this app can't read. Please update the app.") }
    }

    private func raw(_ method: String, _ path: String, _ body: Payload?, token: String?, timeout: Double? = nil) async throws -> Data {
        var r = URLRequest(url: URL(string: path, relativeTo: Config.api)!)
        r.httpMethod = method
        if let timeout { r.timeoutInterval = timeout }
        if let token { r.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization") }
        if let body {
            r.setValue(body.type, forHTTPHeaderField: "Content-Type")
            r.httpBody = body.data
        }
        let data: Data, response: URLResponse
        do { (data, response) = try await session.data(for: r) }
        catch let e as URLError where e.code == .cancelled { throw CancellationError() }
        catch is CancellationError { throw CancellationError() }
        catch {
            let neverLeft: Set<URLError.Code> = [.notConnectedToInternet, .cannotConnectToHost, .cannotFindHost, .dnsLookupFailed, .dataNotAllowed, .internationalRoamingOff]
            var e = APIError.offline
            e.maybeSent = !neverLeft.contains((error as? URLError)?.code ?? .unknown)
            throw e
        }
        let status = (response as? HTTPURLResponse)?.statusCode ?? 500
        guard 200..<300 ~= status else {
            let text = String(decoding: data, as: UTF8.self)
            // Our own errors are short plain text; a proxy's are HTML.
            let ours = status < 500 && !text.isEmpty && text.count < 1500 && !text.hasPrefix("<")
            throw APIError(status: status, message: ours ? text : "metatron isn't responding right now. Please try again.")
        }
        return data
    }

    private static let decoder: JSONDecoder = {
        let d = JSONDecoder()
        d.keyDecodingStrategy = .convertFromSnakeCase
        d.dateDecodingStrategy = .custom { c in
            let s = try c.singleValueContainer().decode(String.self)
            if let date = try? Date(s, strategy: .iso8601.year().month().day().time(includingFractionalSeconds: true)) { return date }
            return try Date(s, strategy: .iso8601)
        }
        return d
    }()
}

/// The refresh token, on this device only (not in backups).
enum Keychain {
    private static let query: [String: Any] = [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: "id.metatron.app",
        kSecAttrAccount as String: "refresh-\(Config.api.host() ?? "")",
    ]
    static func read() -> String? {
        var q = query
        q[kSecReturnData as String] = true
        var out: CFTypeRef?
        guard SecItemCopyMatching(q as CFDictionary, &out) == errSecSuccess, let d = out as? Data else { return nil }
        return String(data: d, encoding: .utf8)
    }
    static func write(_ value: String) throws {
        let data: [String: Any] = [kSecValueData as String: Data(value.utf8)]
        var status = SecItemUpdate(query as CFDictionary, data as CFDictionary)
        if status == errSecItemNotFound {
            let new = query.merging(data) { $1 }.merging([kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly]) { $1 }
            status = SecItemAdd(new as CFDictionary, nil)
        }
        guard status == errSecSuccess else { throw APIError(status: 500, message: "Couldn't save your sign-in on this phone.") }
    }
    static func delete() { SecItemDelete(query as CFDictionary) }
}
