import SwiftUI

// MARK: - The user's own profile, as the dashboard needs it

struct StartupProfile: Codable {
    var companyName, legalName, oneLiner, stage, sector, country, website, pitchDeckUrl: String?
    var deckPublic: Bool?
}

struct Member: Codable, Hashable { var name, role, linkedin: String? }

struct Pitch: Decodable {
    let id: UUID
    let description, problem, solution, marketSize, businessModel, traction, fundingAsk, incorporationCountry, useOfFunds, whyNow, progress, competitors, teamBackground: String?
    let teamMembers: [Member]?

    /// The website's pitch sections, in page order (lib/pitchSections.ts).
    static let sections: [(key: String, label: String, done: (Pitch) -> Bool)] = [
        ("overview", "Overview", { $0.description.filled != nil }),
        ("problem", "Problem & solution", { $0.problem.filled != nil && $0.solution.filled != nil && $0.competitors.filled != nil }),
        ("market", "Market & model", { $0.marketSize.filled != nil && $0.whyNow.filled != nil && $0.businessModel.filled != nil }),
        ("traction", "Traction", { $0.traction.filled != nil && $0.progress.filled != nil }),
        ("raise", "The raise", { $0.fundingAsk.filled != nil && $0.incorporationCountry.filled != nil }),
        ("funds", "Use of funds", { $0.useOfFunds.filled != nil }),
        ("team", "Team", { ($0.teamMembers ?? []).contains { $0.name.filled != nil } && $0.teamBackground.filled != nil }),
    ]
}

struct InvestorProfile: Codable {
    var firmName, investmentThesis, bio, country, website, linkedinUrl, passMessageTemplate: String?
    var sectors, stages: [String]?
    /// Where they invest: regions and countries by name.
    var geographies: [String]?
    /// Every country they are based in, as codes; `country` is the first.
    var countries: [String]?
    var ticketSizeMin, ticketSizeMax: Int?
    var isAccredited: Bool?
    var teamMembers: [Member]?
    /// Worked out by the server.
    var investorScore: InvestorScore?
    var thesisDone: Bool { (investmentThesis.filled ?? bio.filled) != nil && !(sectors ?? []).isEmpty && !(stages ?? []).isEmpty }
}

struct InvestorScore: Codable, Equatable {
    struct Part: Codable, Equatable { let id, label: String; let points: Int; let done: Bool }
    let score: Int
    let parts: [Part]?
}

struct Logo: Decodable { let logoUrl, iconUrl: String? }

/// The founder's links, deck cover and score (GET /founder-extras).
struct FounderExtras: Decodable {
    struct Boost: Decodable, Identifiable { let id: String; let points: Int }
    let founderName, founderLinkedin, companyLinkedin, companyX, companyGithub, deckCoverUrl: String?
    let missing: [Boost]
    let deckPages, angelScore: Int?
    let deckUploadedAt: Date?
}

struct DeckRequest: Decodable, Identifiable {
    let id: UUID
    let status: String
    let message, name, firm: String?
}

struct AngelScore: Decodable {
    let score: Int
    let teamScore, marketScore, tractionScore, pitchScore: Int?
    let reasoning: String?
    let upToDate: Bool?
    var parts: [(String, Int)] { [("Team", teamScore), ("Market", marketScore), ("Traction", tractionScore), ("Pitch", pitchScore)].compactMap { l, v in v.map { (l, $0) } } }
}

/// The 15-question score (GET /angel-score/rating).
struct AngelRating: Decodable {
    struct Area: Decodable { let label: String; let points, of: Int }
    struct Gap: Decodable { let label, section: String }
    /// Nil with too few answers.
    let score: Int?
    let answered, needed, questions: Int
    let areas: [Area]
    let missing: [Gap]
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

/// What to do now, picked by the server. The dashboard shows it.
struct NextStep: Decodable {
    /// Where the button goes: match, edit, kevin, profile or matches.
    struct Action: Decodable { let to, label: String; let value: String? }
    struct Status: Decodable { let text: String; let ok: Bool }
    let title: String
    let detail: String?
    let action: Action?
    let status: [Status]
}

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
    private(set) var logo: Logo?
    private(set) var extras: FounderExtras?
    private(set) var deckRequests: [DeckRequest] = []
    private(set) var angel: AngelScore?
    private(set) var angelRating: AngelRating?
    private(set) var scoring = false
    private(set) var community: CommunityScore?
    private(set) var reviews: [Review] = []
    private(set) var deckViews: [DeckView] = []
    private(set) var rating: (stars: Double, count: Int)?
    private(set) var claim: Claim?
    private(set) var next: NextStep?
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

    func loadIfOld() async { if loadedAt < .now.addingTimeInterval(-60) { await load() } else { await loadNext() } }

    /// Without an answer the last one stays.
    private func loadNext() async {
        if let n: NextStep = try? await request({ try await API.shared.get("/next-step") }) { next = n }
    }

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
        async let n: Void = loadNext()
        if let p = await p { picks = p }
        if let r = await r { requests = r.filter { $0.introAcceptedAt == nil && $0.introPassedAt == nil } }
        if let d = await d { deals = d.sorted { ($0.column.rawValue, $1.updatedAt) < ($1.column.rawValue, $0.updatedAt) } }
        await n
    }

    private func loadFounder() async {
        async let s: StartupProfile?? = get("/profile")
        async let p: [Pitch]? = get("/pitches")
        async let a: AngelScore?? = get("/angel-score")
        async let n: AngelRating?? = get("/angel-score/rating")
        async let c: CommunityScore? = get("/ratings/mine/summary")
        async let r: [Review]? = get("/ratings/mine")
        async let v: [DeckView]? = get("/deck-views/mine")
        async let e: FounderExtras? = get("/founder-extras")
        async let l: Logo? = get("/uploads/logo")
        async let q: [DeckRequest]? = get("/deck-requests")
        if let s = await s { startup = s }
        if let p = await p { pitch = p.first }
        if let a = await a { angel = a }
        if let n = await n { angelRating = n }
        if let c = await c { community = c }
        if let r = await r { reviews = r }
        if let v = await v { deckViews = v }
        if let e = await e { extras = e }
        if let l = await l { logo = l }
        if let q = await q { deckRequests = q.filter { $0.status == "pending" } }
    }

    private struct Rating: Decodable { let investorUserId: UUID; let reviewCount: Int; let avgStars: Double? }
    private func loadInvestor() async {
        async let i: InvestorProfile?? = get("/investor-profile")
        async let l: Logo? = get("/uploads/logo")
        async let s: [Rating]? = get("/investor-profile/review-summaries")
        if let i = await i { investor = i }
        if let l = await l { logo = l }
        if let mine = await s?.first(where: { $0.investorUserId == session.me?.id }), let stars = mine.avgStars { rating = (stars, mine.reviewCount) }
    }

    /// Like the website: founders get their first matches made here,
    /// investors' are brought up to date (the server decides if it's time).
    private func findMatches() async {
        guard let picks, role == .investor || picks.isEmpty else { return }
        finding = true
        if let fresh: [Pick] = try? await request({ try await API.shared.post("/kevin-matches") }) { self.picks = fresh }
        finding = false
        await loadNext()
    }

    /// A new Angel Score only when there's none, or the pitch changed since.
    private func updateAngel() async {
        guard problem == nil, angelRating == nil, angel?.upToDate != true else { return }
        scoring = true
        if let a: AngelScore = try? await request({ try await API.shared.post("/angel-score") }) { angel = a }
        scoring = false
    }

    private struct Status: Decodable { let status: String }
    func act(_ id: String, _ action: String, _ reason: String?) async throws {
        var body = ["action": action]
        body["reason"] = reason
        let _: Status = try await request { try await API.shared.post("/match-page/\(id)/me/act", body) }
        await loadIntros()
    }

    /// Shows up in the founder's deck views.
    func deckOpened(_ id: String, _ page: MatchPage) async {
        let path = page.side == "recipient" ? "/kevin-matches/\(page.id?.path ?? id)/view-deck" : page.otherUserId.map { "/deck-views/\($0.path)" }
        if let path { try? await API.shared.run("POST", path) }
    }

    func answer(_ c: Claim, step: String, _ body: [String: String]? = nil) async throws {
        try await request { try await API.shared.run("POST", "/firm-claim/\(c.id)\(step)", body) }
    }
    // MARK: Changing the profile

    /// Changes one part of the saved profile. Starts from the newest copy, so
    /// anything changed on the website or by Kevin meanwhile is kept.
    func saveStartup(_ change: (inout StartupProfile) -> Void) async throws {
        let saved: StartupProfile? = try await request { try await API.shared.get("/profile") }
        var p = saved ?? StartupProfile()
        change(&p)
        startup = try await request { [p] in try await API.shared.put("/profile", p) }
        changed()
    }
    func saveInvestor(_ change: (inout InvestorProfile) -> Void) async throws {
        let saved: InvestorProfile? = try await request { try await API.shared.get("/investor-profile") }
        var p = saved ?? InvestorProfile()
        change(&p)
        p.investorScore = nil
        try await request { [p] in try await API.shared.run("PUT", "/investor-profile", p) }
        investor = try await request { try await API.shared.get("/investor-profile") }
        changed()
    }
    struct PitchChange: Encodable, Sendable {
        var title, description, problem, solution, marketSize, businessModel, traction, fundingAsk, incorporationCountry, useOfFunds, whyNow, progress, competitors, teamBackground: String?
        var teamMembers: [Member]?
    }
    func savePitch(_ change: PitchChange) async throws {
        if let id = pitch?.id {
            pitch = try await request { try await API.shared.put("/pitches/\(id.path)", change) }
        } else {
            var new = change
            new.title = startup?.companyName.filled ?? "My startup"
            pitch = try await request { [new] in try await API.shared.post("/pitches", new) }
        }
        changed()
    }
    func saveLink(_ field: String, _ value: String) async throws {
        extras = try await request { try await API.shared.patch("/founder-extras", ["field": field, "value": value]) }
        changed()
    }
    /// The dashboard's scores and matches build on the profile.
    private func changed() { loadedAt = .distantPast }

    func setDeckPublic(_ on: Bool) async throws {
        let before = startup?.deckPublic
        startup?.deckPublic = on
        do { try await request { try await API.shared.run("PUT", "/uploads/pitch-deck/visibility", ["public": on]) } }
        catch { startup?.deckPublic = before; throw error }
    }
    func answer(_ r: DeckRequest, share: Bool) async throws {
        try await request { try await API.shared.run("POST", "/deck-requests/\(r.id.path)/\(share ? "approve" : "decline")") }
        deckRequests.removeAll { $0.id == r.id }
    }
    private struct Read: Decodable { let extractionError: String? }
    /// Returns what went wrong when the deck was saved but Kevin couldn't read it.
    func uploadDeck(_ file: API.Upload) async throws -> String? {
        let answer: Read = try await request { try await API.shared.upload("/uploads/pitch-deck", file) }
        try? await request { try await API.shared.run("POST", "/uploads/pitch-deck/cover") }
        await load()
        return answer.extractionError
    }
    func fillFromDeck() async throws -> String? {
        let answer: Read = try await request { try await API.shared.post("/uploads/pitch-deck/reimport") }
        await load()
        return answer.extractionError
    }
    func removeDeck() async throws {
        try await request { try await API.shared.run("DELETE", "/uploads/pitch-deck") }
        await load()
    }
    func uploadLogo(_ file: API.Upload) async throws {
        try await request { let _: Logo = try await API.shared.upload("/uploads/logo", file) }
        try await reloadLogo()
    }
    func logoFromWebsite() async throws {
        try await request { try await API.shared.run("POST", "/uploads/logo/from-website") }
        try await reloadLogo()
    }
    func reloadLogo() async throws { logo = try await request { try await API.shared.get("/uploads/logo") } }

    func dismissClaim(_ c: Claim) { UserDefaults.standard.set(true, forKey: "claim-\(c.id)"); claim = nil }
}
