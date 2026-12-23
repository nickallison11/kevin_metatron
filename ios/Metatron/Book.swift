import SwiftUI

// MARK: - The user's own profile, as the dashboard needs it

struct StartupProfile: Decodable { let companyName, pitchDeckUrl: String? }

struct Pitch: Decodable {
    struct Member: Decodable { let name: String? }
    let description, problem, solution, marketSize, businessModel, traction, fundingAsk, incorporationCountry, useOfFunds: String?
    let teamMembers: [Member]?

    /// The website's pitch sections, in page order (lib/pitchSections.ts).
    static let sections: [(key: String, label: String, done: (Pitch) -> Bool)] = [
        ("overview", "Overview", { $0.description.filled != nil }),
        ("problem", "Problem & solution", { $0.problem.filled != nil && $0.solution.filled != nil }),
        ("market", "Market & model", { $0.marketSize.filled != nil && $0.businessModel.filled != nil }),
        ("traction", "Traction", { $0.traction.filled != nil }),
        ("raise", "The raise", { $0.fundingAsk.filled != nil && $0.incorporationCountry.filled != nil }),
        ("funds", "Use of funds", { $0.useOfFunds.filled != nil }),
        ("team", "Team", { ($0.teamMembers ?? []).contains { $0.name.filled != nil } }),
    ]
}

struct InvestorProfile: Decodable {
    let firmName, investmentThesis, bio, country: String?
    let sectors, stages: [String]?
    let ticketSizeMin, ticketSizeMax: Int?
    var thesisDone: Bool { (investmentThesis.filled ?? bio.filled) != nil && !(sectors ?? []).isEmpty && !(stages ?? []).isEmpty }
}

struct AngelScore: Decodable {
    let score: Int
    let teamScore, marketScore, tractionScore, pitchScore: Int?
    let reasoning: String?
    let upToDate: Bool?
    var parts: [(String, Int)] { [("Team", teamScore), ("Market", marketScore), ("Traction", tractionScore), ("Pitch", pitchScore)].compactMap { l, v in v.map { (l, $0) } } }
}

struct CommunityScore: Decodable {
    let ratingCount: Int
    let communityScore, avgTeamScore, avgMarketScore, avgTractionScore, avgProductScore: Double?
}

struct Review: Decodable, Identifiable {
    let id: UUID
    let tier: String
    let overallStars: Int
    let comment, reviewerName, reviewerEmail, reviewerRole: String?
    let isFlagged: Bool
    let createdAt: Date
    var kind: String {
        if tier != "platform" { return tier == "reviewer" ? "Reviewer" : "Guest" }
        return reviewerRole == "INVESTOR" ? "Investor" : reviewerRole == "INTERMEDIARY" ? "Connector" : "Founder"
    }
}

struct DeckView: Decodable, Identifiable {
    let id: UUID
    let viewedAt: Date
    let viewerOrg, viewerEmail: String?
}

/// "Is this you?": a listed firm or startup at the account's domain.
struct Claim: Decodable, Identifiable { let id, name, domain: String; let instant: Bool }

// MARK: - The store

/// Matches, intros and the dashboard's numbers for the signed-in user.
@MainActor @Observable final class Book {
    let role: Role
    private let session: Session
    /// Nil until loaded.
    private(set) var picks: [Pick]?
    private(set) var finding = false
    private(set) var requests: [IntroRequest] = []
    private(set) var deals: [Deal] = []
    private(set) var startup: StartupProfile?
    private(set) var pitch: Pitch?
    private(set) var investor: InvestorProfile?
    private(set) var hasLogo = false
    private(set) var angel: AngelScore?
    private(set) var scoring = false
    private(set) var community: CommunityScore?
    private(set) var reviews: [Review] = []
    private(set) var deckViews: [DeckView] = []
    private(set) var rating: (stars: Double, count: Int)?
    private(set) var claim: Claim?
    private(set) var loaded = false
    private(set) var problem: String?
    private var loadedAt = Date.distantPast
    private var loading: Task<Void, Never>?
    /// The match page shown over the app.
    var opened: OpenMatch?

    init(role: Role, session: Session) { self.role = role; self.session = session }

    var openPicks: [Pick] { (picks ?? []).filter { $0.introRequestedAt == nil } }
    var newThisWeek: Int { (picks ?? []).filter(\.isNew).count }
    var hasDeck: Bool { startup?.pitchDeckUrl.filled != nil }
    var missing: [(key: String, label: String)] {
        Pitch.sections.filter { s in pitch.map { !s.done($0) } ?? true }.map { ($0.key, $0.label) }
    }

    /// Runs a request; a sign-in that no longer works goes to the sign-in screen.
    func request<T: Sendable>(_ work: () async throws -> T) async throws -> T {
        do { return try await work() }
        catch let e as APIError where e.status == 401 { session.expired(); throw e }
    }

    func loadIfOld() async { if loadedAt < .now.addingTimeInterval(-60) { await load() } }

    /// One load at a time. It finishes even when the screen that asked goes away.
    func load() async {
        if loading == nil {
            loading = Task { await reload(); loading = nil }
        }
        await loading?.value
    }

    private func reload() async {
        problem = nil
        async let intros: Void = loadIntros()
        async let own: Void = role == .founder ? loadFounder() : loadInvestor()
        async let claims: Claims? = get("/firm-claim")
        _ = await (intros, own)
        claim = await claims?.suggestions.first { !UserDefaults.standard.bool(forKey: "claim-\($0.id)") }
        if problem == nil { loadedAt = .now; loaded = true }
        await findMatches()
        if role == .founder { await updateAngel() }
    }
    private struct Claims: Decodable { let suggestions: [Claim] }

    private func get<T: Decodable & Sendable>(_ path: String) async -> T? {
        do { return try await request { try await API.shared.get(path) } }
        catch is CancellationError { return nil }
        catch { problem = error.localizedDescription; return nil }
    }

    private func loadIntros() async {
        async let p: [Pick]? = get("/kevin-matches")
        async let r: [IntroRequest]? = get("/kevin-matches/received-intros")
        async let d: [Deal]? = get("/kevin-matches/deals")
        if let p = await p { picks = p }
        if let r = await r { requests = r.filter { $0.introAcceptedAt == nil && $0.introPassedAt == nil } }
        if let d = await d { deals = d.sorted { ($0.column.rawValue, $1.updatedAt) < ($1.column.rawValue, $0.updatedAt) } }
    }

    private func loadFounder() async {
        async let s: StartupProfile?? = get("/profile")
        async let p: [Pitch]? = get("/pitches")
        async let a: AngelScore?? = get("/angel-score")
        async let c: CommunityScore? = get("/ratings/mine/summary")
        async let r: [Review]? = get("/ratings/mine")
        async let v: [DeckView]? = get("/deck-views/mine")
        if let s = await s { startup = s }
        if let p = await p { pitch = p.first }
        if let a = await a { angel = a }
        if let c = await c { community = c }
        if let r = await r { reviews = r }
        if let v = await v { deckViews = v }
    }

    private struct Logo: Decodable { let logoUrl: String? }
    private struct Rating: Decodable { let investorUserId: UUID; let reviewCount: Int; let avgStars: Double? }
    private func loadInvestor() async {
        async let i: InvestorProfile?? = get("/investor-profile")
        async let l: Logo? = get("/uploads/logo")
        async let s: [Rating]? = get("/investor-profile/review-summaries")
        if let i = await i { investor = i }
        if let l = await l { hasLogo = l.logoUrl.filled != nil }
        if let mine = await s?.first(where: { $0.investorUserId == session.me?.id }), let stars = mine.avgStars { rating = (stars, mine.reviewCount) }
    }

    /// Like the website: founders get their first matches made here,
    /// investors' are brought up to date (the server decides if it's time).
    private func findMatches() async {
        guard let picks, role == .investor || picks.isEmpty else { return }
        finding = true
        if let fresh: [Pick] = try? await request({ try await API.shared.post("/kevin-matches") }) { self.picks = fresh }
        finding = false
    }

    /// A new Angel Score only when there's none, or the pitch changed since.
    private func updateAngel() async {
        guard problem == nil, angel?.upToDate != true else { return }
        scoring = true
        if let a: AngelScore = try? await request({ try await API.shared.post("/angel-score") }) { angel = a }
        scoring = false
    }

    private struct Status: Decodable { let status: String }
    func act(_ id: UUID, _ action: String, _ reason: String?) async throws {
        var body = ["action": action]
        body["reason"] = reason
        let _: Status = try await request { try await API.shared.post("/match-page/\(id.path)/me/act", body) }
        await loadIntros()
    }

    /// Shows up in the founder's deck views.
    func deckOpened(_ id: UUID, _ page: MatchPage) async {
        let path = page.side == "recipient" ? "/kevin-matches/\(id.path)/view-deck" : page.otherUserId.map { "/deck-views/\($0.path)" }
        if let path { try? await API.shared.run("POST", path) }
    }

    func answer(_ c: Claim, step: String, _ body: [String: String]? = nil) async throws {
        try await request { try await API.shared.run("POST", "/firm-claim/\(c.id)\(step)", body) }
    }
    func dismissClaim(_ c: Claim) { UserDefaults.standard.set(true, forKey: "claim-\(c.id)"); claim = nil }
}
