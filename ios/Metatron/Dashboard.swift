import SwiftUI

struct DashboardView: View {
    @Environment(Session.self) private var session
    @Environment(Store.self) private var store
    @Environment(Book.self) private var book
    @Environment(\.scenePhase) private var phase
    private var founder: Bool { book.role == .founder }

    private var greeting: String {
        let h = Calendar.current.component(.hour, from: .now)
        return h < 12 ? "Good morning" : h < 18 ? "Good afternoon" : "Good evening"
    }
    private var name: String? {
        let first = session.me?.firstName.filled
        return founder ? first ?? book.startup?.companyName.filled : book.investor?.firmName.filled ?? first
    }
    /// The main job is done: a deck or full pitch, or a thesis.
    private var ready: Bool { founder ? book.hasDeck || book.missing.isEmpty : book.investor?.thesisDone ?? false }
    private var gettingStarted: Bool { session.me.map { $0.preferredChannel != nil && !($0.connected && ready) } ?? false }

    var body: some View {
        NavigationStack {
            Page {
                if book.loaded { content }
                else if let p = book.problem {
                    VStack(spacing: 14) {
                        Text(p).foregroundStyle(Color.muted).multilineTextAlignment(.center)
                        Button("Try again") { Task { await book.load() } }.buttonStyle(Pill(primary: false))
                    }.frame(maxWidth: .infinity).padding(.top, 160)
                } else { Loader().padding(.top, 180) }
            }
            .refreshable { await book.load() }
            .topBar()
        }
        .task(id: phase) { if phase == .active { await book.loadIfOld() } }
    }

    @ViewBuilder private var content: some View {
        (Text(greeting + (name == nil ? "" : ", ")).font(.serif(36)) + Text(name ?? "").font(.serif(36, italic: true)).foregroundStyle(Color.steel))
            .fixedSize(horizontal: false, vertical: true)
        if let p = book.problem { Text(p).font(.ui(14)).foregroundStyle(Color.danger) }
        if !founder, !book.requests.isEmpty || book.deals.contains(where: { $0.column == .requested }) || book.newThisWeek > 0 || book.rating != nil { summary }
        if let c = book.claim { ClaimCard(claim: c).id(c.id) }
        if gettingStarted, let me = session.me { GetStarted(me: me, ready: ready) }
        waiting
        if let n = book.next, book.requests.isEmpty, !gettingStarted { nextStep(n) }
        spotlight
        if !book.deals.isEmpty { DealsCard(deals: book.deals, title: founder ? "Your intros" : "Your deals", other: founder ? "Investor" : "Founder") }
        if founder { FounderCards() } else if !profileMissing.isEmpty { profile }
    }

    // MARK: Investor

    private var profileMissing: [String] {
        let p = book.investor
        return [("logo", book.logo?.logoUrl.filled != nil), ("firm name", p?.firmName.filled != nil), ("thesis", (p?.investmentThesis.filled ?? p?.bio.filled) != nil),
                ("stages and sectors", !(p?.stages ?? []).isEmpty && !(p?.sectors ?? []).isEmpty),
                ("cheque size", p?.ticketSizeMin != nil || p?.ticketSizeMax != nil), ("country", p?.country.filled != nil)].filter { !$0.1 }.map(\.0)
    }
    private var summary: some View {
        let open = book.deals.count { $0.column == .requested }
        return Flow {
            if !book.requests.isEmpty { Chip("\(book.requests.count) waiting on you", color: .brandText) }
            if open > 0 { Chip("\(open) open intro\(open == 1 ? "" : "s")") }
            if book.newThisWeek > 0 { Chip("\(book.newThisWeek) new this week", color: .good) }
            if let r = book.rating { Chip("★ \(r.stars.oneDecimal) from \(r.count) founder\(r.count == 1 ? "" : "s")", color: .star) }
        }
    }
    private var profile: some View {
        ProgressCard(title: "Profile", done: 6 - profileMissing.count, total: 6, missing: profileMissing[0]) {
            switch profileMissing.first {
            case "firm name": store.edit(.firm)
            case "thesis": store.edit(.thesis)
            case "logo", nil: store.tab = .profile
            default: store.edit(.focus)
            }
        }
    }

    // MARK: Requests and the next step

    @ViewBuilder private var waiting: some View {
        ForEach(Array(book.requests.enumerated()), id: \.element.id) { i, r in
            Card(fill: .feature) {
                if i == 0 { Eyebrow(founder ? "Next step from Kevin" : "Waiting on you", color: .steel) }
                HStack(alignment: .top, spacing: 12) {
                    Tile(name: r.name ?? "?", url: r.logoUrl, fill: .card)
                    VStack(alignment: .leading, spacing: 4) {
                        Text("\(r.name ?? (founder ? "An investor" : "A founder")) wants to connect with you").font(.serif(24)).fixedSize(horizontal: false, vertical: true)
                        let meta = [r.ownContact ? nil : r.criteria?.text, r.angelScore.map { "Angel Score \($0)" }, r.sector.filled?.firstOfList, r.stage.filled?.stageName, r.country.filled?.placeName, r.introRequestedAt.ago]
                        Text(meta.compactMap { $0 }.joined(separator: " · ")).font(.ui(13)).foregroundStyle(Color.muted)
                    }
                }
                if let o = r.oneLiner.filled { Text(o).lineLimit(3) }
                if i == 0 { Text("Reply within 48 hours to keep momentum.").font(.ui(14)).foregroundStyle(Color.muted) }
                Button("Review") { book.opened = OpenMatch(r.id) }.buttonStyle(Pill())
            }
        }
    }

    private func nextStep(_ n: NextStep) -> some View {
        Card(fill: .feature) {
            Eyebrow("Next step from Kevin", color: .steel)
            Text(n.title).font(.serif(27)).fixedSize(horizontal: false, vertical: true)
            if let d = n.detail { Text(d).font(.ui(14)).foregroundStyle(Color.muted) }
            if let a = n.action {
                if a.to == "matches" { NavigationLink(a.label) { MatchesView() }.buttonStyle(Pill()) }
                else { Button(a.label) { go(a) }.buttonStyle(Pill()) }
            }
            if !n.status.isEmpty {
                Flow { ForEach(n.status, id: \.text) { Chip($0.text, color: $0.ok ? .good : .star) } }
            }
        }
    }
    private func go(_ a: NextStep.Action) {
        switch (a.to, a.value) {
        case ("match", let id?): if let id = UUID(uuidString: id) { book.opened = OpenMatch(id) }
        case ("kevin", let text?): store.write(text)
        case ("edit", "thesis"): store.edit(.thesis)
        case ("edit", "focus"): store.edit(.focus)
        case ("edit", "company"): store.edit(.company)
        case ("edit", let section?): store.edit(.pitch(section))
        default: store.tab = .profile
        }
    }

    // MARK: Matches

    @ViewBuilder private var spotlight: some View {
        HStack(alignment: .firstTextBaseline) {
            Text("Top matches").font(.serif(25))
            if founder, book.newThisWeek > 0 { Text("\(book.newThisWeek) new this week").font(.ui(13)).foregroundStyle(Color.muted) }
            Spacer()
            if let n = book.picks?.count, n > 0 { NavigationLink("See all") { MatchesView() }.font(.ui(15, "Medium")).frame(minHeight: 44) }
        }
        if !book.openPicks.isEmpty {
            ScrollView(.horizontal) {
                LazyHStack(spacing: 12) {
                    ForEach(book.openPicks.prefix(10)) { p in
                        Button { book.opened = OpenMatch(p.id) } label: { MatchTile(pick: p) }.buttonStyle(.plain)
                            .containerRelativeFrame(.horizontal) { w, _ in w * 0.88 }
                    }
                }.scrollTargetLayout()
            }
            .scrollIndicators(.hidden).scrollTargetBehavior(.viewAligned).scrollClipDisabled()
        } else if book.finding {
            Card { Loader(label: "Finding matches") }
        } else {
            Card {
                Text(!founder ? "Kevin brings new founders every week. Sharpen your thesis to get better picks."
                     : book.picks?.isEmpty == false ? "Kevin brings new matches every week." : "No matches yet. Complete your profile so Kevin can match you.")
                    .foregroundStyle(Color.muted)
            }
        }
    }
}

/// How much of the pitch or profile is filled in, and what's next.
struct ProgressCard: View {
    let title: String
    let done, total: Int
    let missing: String?
    let open: () -> Void
    var body: some View {
        Card {
            HStack { Text(title).font(.serif(23)); Spacer(); Text("\(done)/\(total)").font(.mono(13)).foregroundStyle(Color.muted) }
            HStack(spacing: 5) { ForEach(0..<total, id: \.self) { i in Capsule().fill(i < done ? Color.brand : .tint).frame(height: 5) } }.accessibilityHidden(true)
            if let missing {
                HStack {
                    Text("Missing: \(missing)").foregroundStyle(Color.muted); Spacer()
                    Button("Add it", action: open).font(.ui(15, "SemiBold")).frame(minHeight: 44)
                }
            }
        }
    }
}

// MARK: - Intros

struct DealsCard: View {
    @Environment(Book.self) private var book
    let deals: [Deal]
    let title, other: String
    @State private var all = false
    var body: some View {
        Card {
            VStack(alignment: .leading, spacing: 4) {
                Text(title).font(.serif(23))
                Text([(Deal.Column.requested, "requested"), (.connected, "connected"), (.closed, "closed")].compactMap { c, l in
                    let n = deals.count { $0.column == c }
                    return n > 0 ? "\(n) \(l)" : nil
                }.joined(separator: " · ")).font(.ui(13)).foregroundStyle(Color.muted)
            }
            ForEach(all ? deals : Array(deals.prefix(5))) { d in
                Button { book.opened = OpenMatch(d.id) } label: {
                    HStack(spacing: 12) {
                        Tile(name: d.name ?? other, size: 38, url: d.logoUrl)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(d.name ?? other).font(.ui(15, "SemiBold")).lineLimit(1)
                            Text(d.note(other)).font(.ui(13)).foregroundStyle(Color.muted)
                        }
                        Spacer(minLength: 0)
                        Circle().fill(d.column == .connected ? Color.good : d.column == .requested ? .star : .muted.opacity(0.4)).frame(width: 8, height: 8)
                    }.contentShape(.rect)
                }.buttonStyle(.plain)
            }
            if deals.count > 5 { Button(all ? "Show fewer" : "Show all \(deals.count)") { withAnimation { all.toggle() } }.font(.ui(15, "Medium")).frame(minHeight: 44) }
        }
    }
}

// MARK: - Founder

struct FounderCards: View {
    @Environment(Session.self) private var session
    @Environment(Store.self) private var store
    @Environment(Book.self) private var book
    @State private var more = false

    private var publicPage: URL? { session.me.map { Config.web.appending(path: "startups/\($0.id.path)") } }

    var body: some View {
        ProgressCard(title: "Your pitch", done: Pitch.sections.count - book.missing.count, total: Pitch.sections.count, missing: book.missing.first?.label.lowercased()) {
            if let m = book.missing.first { store.edit(.pitch(m.key)) }
        }
        if let r = book.angelRating { rating(r) } else { angel }
        if let c = book.community { community(c) }
        deckViews
        if let page = publicPage { share(page) }
    }

    private func rating(_ r: AngelRating) -> some View {
        Card {
            HStack(alignment: .firstTextBaseline, spacing: 4) {
                Text("Angel Score").font(.serif(23)); Spacer()
                Text(r.score.map(String.init) ?? "–").font(.serif(40)); Text("/100").foregroundStyle(Color.muted)
            }
            Text(r.score == nil ? "Not enough answers yet: \(r.answered) of \(r.questions). Your score starts at \(r.needed)." : "Based on what you told Kevin.")
                .font(.ui(14)).foregroundStyle(Color.muted).fixedSize(horizontal: false, vertical: true)
            ForEach(r.areas, id: \.label) { ScoreRow(label: $0.label, value: Double($0.points), max: Double($0.of), showsMax: true) }
            if r.score != nil && r.areas.isEmpty { Text("Points per area are part of Basic and Pro.").font(.ui(14)).foregroundStyle(Color.muted) }
            if !r.missing.isEmpty {
                Text("Missing answers").font(.ui(14, "Medium"))
                Flow(gap: 8) {
                    ForEach(r.missing, id: \.label) { m in
                        Button { store.edit(.pitch(m.section)) } label: { FilterPill(text: m.label, on: false) }.buttonStyle(.plain)
                    }
                }
            }
        }
    }

    private var angel: some View {
        Card {
            HStack(alignment: .firstTextBaseline, spacing: 4) {
                Text("Angel Score").font(.serif(23)); Spacer()
                Text(book.angel.map { "\($0.score)" } ?? "–").font(.serif(40)); Text("/100").foregroundStyle(Color.muted)
            }
            if let a = book.angel {
                let weakest = a.parts.min { $0.1 < $1.1 }
                ForEach(a.parts, id: \.0) { ScoreRow(label: $0.0, value: Double($0.1), max: 25, color: $0.0 == weakest?.0 ? .star : .brand) }
                if let weakest {
                    HStack {
                        Text("\(weakest.0) is holding you back.").font(.ui(14)).foregroundStyle(Color.muted); Spacer()
                        Button("Improve it") { store.tab = .profile }.font(.ui(15, "SemiBold")).frame(minHeight: 44)
                    }
                    if let r = a.reasoning.filled {
                        Text(r).font(.ui(14)).foregroundStyle(Color.muted).lineLimit(more ? nil : 3)
                        if r.count > 140 { Button(more ? "Less" : "More") { withAnimation { more.toggle() } }.font(.ui(14, "Medium")).frame(minHeight: 44) }
                    }
                } else { Text("The breakdown is part of Basic and Pro.").font(.ui(14)).foregroundStyle(Color.muted) }
                if book.scoring { Text("Updating…").font(.ui(13)).foregroundStyle(Color.muted) }
            } else if book.scoring { Loader(label: "Scoring") } else {
                Text("Kevin scores you once your pitch is in.").foregroundStyle(Color.muted)
            }
        }
    }

    private func community(_ c: CommunityScore) -> some View {
        Card {
            HStack(alignment: .firstTextBaseline) {
                Text("Community score").font(.serif(23)); Spacer()
                if let s = c.communityScore { Text("★ \(s.oneDecimal)").font(.ui(17, "SemiBold")).foregroundStyle(Color.star) }
            }
            if c.ratingCount == 0 {
                Text("No reviews yet.").foregroundStyle(Color.muted)
            } else {
                ForEach([("Team", c.avgTeamScore), ("Market", c.avgMarketScore), ("Traction", c.avgTractionScore), ("Product", c.avgProductScore)], id: \.0) { l, v in
                    if let v { ScoreRow(label: l, value: v, max: 5, color: .star) }
                }
                ForEach(book.reviews.prefix(3)) { r in
                    Divider()
                    HStack { Text(String(repeating: "★", count: r.overallStars)).foregroundStyle(Color.star).accessibilityLabel("\(r.overallStars) out of 5 stars"); Spacer(); Chip(r.kind) }
                    if r.isFlagged { Text("Flagged by Kevin, hidden from your public page.").foregroundStyle(Color.muted) }
                    else if let t = r.comment.filled { Text(t).fixedSize(horizontal: false, vertical: true) }
                    Text("\(r.reviewerName.filled ?? r.reviewerEmail.filled ?? "Reviewer") · \(r.createdAt.ago)").font(.ui(13)).foregroundStyle(Color.muted)
                }
            }
        }
    }

    private var deckViews: some View {
        Card {
            let recent = book.deckViews.count { $0.viewedAt > .now.addingTimeInterval(-30 * 86400) }
            HStack(alignment: .firstTextBaseline) {
                Text("Who viewed your deck").font(.serif(23)); Spacer()
                if recent > 0 { Text("\(recent) in 30 days").font(.ui(13)).foregroundStyle(Color.muted) }
            }
            if book.deckViews.isEmpty {
                Text(book.hasDeck ? "No deck views yet." : "Add your deck to see who opens it.").foregroundStyle(Color.muted)
                if !book.hasDeck { Button("Add your deck") { store.tab = .profile }.buttonStyle(Pill(primary: false)) }
            }
            ForEach(book.deckViews.prefix(5)) { v in
                HStack { Text(v.viewerOrg.filled ?? v.viewerEmail.filled ?? "Anonymous visitor").lineLimit(1); Spacer(); Text(v.viewedAt.ago).foregroundStyle(Color.muted) }
            }
        }
    }

    private func share(_ page: URL) -> some View {
        let company = book.startup?.companyName.filled ?? "my startup"
        return HStack {
            ShareLink(item: page) { Label("Share", systemImage: "square.and.arrow.up") }.buttonStyle(Pill(primary: false, wide: true)).accessibilityLabel("Share your startup")
            ShareLink(item: "Hi,\n\nI'd really value your honest take on \(company). It takes two minutes: rate our team, market, traction and product here:\n\n\(page.absoluteString)\n\nThank you!",
                      subject: Text("Would you review \(company) on metatron?")) { Text("Ask for a review") }.buttonStyle(Pill(primary: false, wide: true))
        }
    }
}

// MARK: - First steps for new accounts

struct GetStarted: View {
    @Environment(Session.self) private var session
    @Environment(Store.self) private var store
    @Environment(Book.self) private var book
    @Environment(\.scenePhase) private var phase
    let me: Me
    let ready: Bool
    @State private var link: URL?
    @State private var aiConnected = false
    private struct Connection: Decodable {}
    private var app: String { me.preferredChannel == "telegram" ? "Telegram" : "WhatsApp" }

    var body: some View {
        Card {
            Text("Get started with Kevin").font(.serif(23))
            step(1, me.connected ? "Kevin is on \(app)" : "Say hi to Kevin on \(app)", done: me.connected) {
                if let link { Link("Open", destination: link).buttonStyle(Pill()) } else { ProgressView().frame(width: 60) }
            }
            Divider()
            step(2, book.role == .investor ? "Set your investment thesis" : me.isBasic || me.isPro ? "Upload your pitch deck" : "Fill in your pitch", done: ready) {
                Button("Open") { store.tab = .profile }.buttonStyle(Pill(primary: false))
            }
            Divider()
            step(3, book.role == .investor ? "See your first founders" : "See your first investor matches", done: false) {
                if ready { NavigationLink("Open") { MatchesView() }.buttonStyle(Pill(primary: false)) } else { Image(systemName: "lock").foregroundStyle(Color.muted).accessibilityLabel("After step 2") }
            }
            Divider()
            step(4, aiConnected ? "Kevin is in your AI" : "Use Kevin in your AI (optional)", done: aiConnected) {
                Link("Open", destination: Config.web.appending(path: book.role == .investor ? "investor/kevin" : "startup/kevin")).buttonStyle(Pill(primary: false))
            }
        }
        // Coming back from WhatsApp or Telegram: see if the message arrived.
        .task(id: phase) {
            guard phase == .active else { return }
            if !me.connected {
                if link == nil { await prepare() }
                for _ in 0..<15 where !me.connected {
                    await session.refresh()
                    do { try await Task.sleep(for: .seconds(4)) } catch { return }
                }
            }
        }
        .task { if let c: [Connection] = try? await API.shared.get("/mcp-auth/connections") { aiConnected = !c.isEmpty } }
    }

    /// The app sends a one-time code, so the number or account is the user's own.
    private func prepare() async {
        link = try? await KevinLink.make(app, hello: "Hi Kevin, I just signed up on metatron. ")
    }

    private func step(_ n: Int, _ title: String, done: Bool, @ViewBuilder _ action: () -> some View) -> some View {
        HStack(spacing: 12) {
            Group { if done { Image(systemName: "checkmark").fontWeight(.semibold).accessibilityLabel("Done") } else { Text("\(n)") } }
                .font(.mono(13)).foregroundStyle(done ? Color.brandText : .ink).frame(width: 30, height: 30).background(done ? Color.brand.opacity(0.2) : .tint, in: .circle)
            Text(title).font(.ui(15, "Medium")).fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
            if !done { action() }
        }
    }
}

// MARK: - "Is this you?"

struct ClaimCard: View {
    @Environment(Book.self) private var book
    let claim: Claim
    @State private var email = ""
    @State private var code = ""
    @State private var sent = false
    @State private var busy = false
    @State private var done = false
    @State private var problem: String?

    var body: some View {
        Card {
            if done { Text("\(claim.name) is yours").font(.ui(17, "SemiBold")).foregroundStyle(Color.good) } else {
                Eyebrow("Is this you?")
                VStack(alignment: .leading, spacing: 2) { Text(claim.name).font(.ui(17, "SemiBold")); Text(claim.domain).font(.ui(14)).foregroundStyle(Color.muted) }
                if !claim.instant {
                    if sent {
                        Text("Code sent to \(email)").font(.ui(14)).foregroundStyle(Color.muted)
                        TextField("6-digit code", text: $code).keyboardType(.numberPad).textContentType(.oneTimeCode).modifier(FieldBox())
                    } else {
                        TextField("you@\(claim.domain)", text: $email).keyboardType(.emailAddress).textInputAutocapitalization(.never).autocorrectionDisabled()
                            .accessibilityLabel("Work email").modifier(FieldBox())
                    }
                }
                if let problem { Text(problem).font(.ui(14)).foregroundStyle(Color.danger) }
                HStack {
                    Button(claim.instant ? "Claim" : sent ? "Confirm" : "Send code", action: next).buttonStyle(Pill()).disabled(busy || (!claim.instant && (sent ? code.isEmpty : !email.contains("@"))))
                    if sent { Button("Change email") { sent = false; code = ""; problem = nil }.buttonStyle(Pill(primary: false)) }
                    else { Button("Not me") { book.dismissClaim(claim) }.buttonStyle(Pill(primary: false)) }
                }.disabled(busy)
            }
        }
    }

    private func next() {
        busy = true; problem = nil
        Task {
            do {
                if claim.instant { try await book.answer(claim, step: "") }
                else if !sent { try await book.answer(claim, step: "/code", ["email": email]); sent = true; busy = false; return }
                else { try await book.answer(claim, step: "/confirm", ["email": email, "code": code]) }
                done = true
                try? await Task.sleep(for: .seconds(1.2))
                // Matches, intros and details from the list now belong to this account.
                await book.load()
            } catch { problem = error.localizedDescription }
            busy = false
        }
    }
}
