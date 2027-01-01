import SwiftUI

// MARK: - What the server sends

/// A startup in the directory (GET /ratings/startups).
struct StartupRow: Decodable {
    let userId: UUID
    let companyName, oneLiner, stage, sector, country, pitchDeckUrl, logoUrl: String?
    let angelScore: Int?
    let communityScore: Double?
    let ratingCount: Int
    let verified: Bool
}

/// An investor in the directory (GET /investor-profile/all).
struct InvestorRow: Decodable {
    let userId: UUID
    let firmName, bio, country, logoUrl: String?
    let sectors, stages, countries: [String]?
    let ticketSizeMin, ticketSizeMax: Int?
    let investorScore: InvestorScore?
    let verified: Bool
}
struct ReviewSummary: Decodable { let investorUserId: UUID; let reviewCount: Int; let avgStars: Double? }

struct StartupDetail: Decodable {
    struct Profile: Decodable { let companyName, oneLiner, stage, sector, country, website, companyLinkedinUrl, companyXUrl, companyGithubUrl, pitchDeckUrl, logoUrl: String?; let deckPublic: Bool? }
    struct Entry: Decodable {
        let id: UUID
        let label: String
        let overallStars: Int
        let teamScore, marketScore, tractionScore, productScore: Int?
        let comment: String?
        let createdAt: Date
        var line: ReviewLine { ReviewLine(id: id, stars: overallStars, label: label, comment: comment, at: createdAt) }
    }
    let profile: Profile
    let angelScore: AngelScore?
    let angelRating: AngelRating?
    let communityScore: CommunityScore?
    let reviews: [Entry]
}
struct MyStartupReview: Decodable { let review: StartupDetail.Entry?; let namedLabel, hiddenLabel: String }

struct InvestorDetail: Decodable {
    struct Profile: Decodable {
        let firmName, bio, investmentThesis, country, website, logoUrl: String?
        let sectors, stages, countries: [String]?
        let ticketSizeMin, ticketSizeMax: Int?
        let teamMembers: [Member]
    }
    struct Summary: Decodable { let reviewCount: Int; let avgStars, pctRespondedFast, pctUsefulFeedback, pctFounderFriendly, pctWouldPitchAgain: Double? }
    struct Entry: Decodable {
        let id: UUID
        let overallStars: Int
        let respondedFast, usefulFeedback, founderFriendly, wouldPitchAgain, isMine, showName: Bool
        let comment: String?
        let createdAt: Date
        let reviewerLabel: String
        var line: ReviewLine { ReviewLine(id: id, stars: overallStars, label: reviewerLabel, comment: comment, at: createdAt) }
    }
    struct LinkedIn: Decodable {
        let personName, headline, firmIndustry, firmSize, firmHq, personUrl, companyUrl: String?
        let career: [String]
        let firmFounded: Int?
    }
    let profile: Profile
    let summary: Summary
    let reviews: [Entry]
    let canReview: Bool
    let investorScore: InvestorScore?
    let linkedin: LinkedIn?
    let namedLabel, hiddenLabel: String?
}

// MARK: - One entry in Browse

struct Listing: Identifiable {
    let id: String
    let user: UUID?
    let name: String
    let blurb, country, logo, score: String?
    let sectors, stages: [String]
    var min, max: Int?
    var stars: Double?
    var reviews = 0
    var hasDeck = false
    var verified = false
    /// An investor can be based in several countries.
    var countries: [String] = []
    /// Kevin's match with them, and their request to meet, if any.
    var pick: Pick?
    var request: IntroRequest?

    var fit: Int? { pick?.score }
    var place: String? { country.filled?.firstOfList.placeName }
    var places: [String] { countries.isEmpty ? [place].compactMap { $0 } : countries.map(\.placeName) }
    var chips: [String] { (stages.prefix(2).map(\.stageName) + sectors.prefix(2).map(\.sectorName) + [chequeSize(min, max)].compactMap { $0 }).filter { $0.count <= 28 } }
    var status: (text: String, color: Color)? {
        if request != nil { return ("Wants to meet", .brandText) }
        guard let p = pick else { return nil }
        if p.introAcceptedAt != nil { return ("Connected", .good) }
        if p.introPassedAt != nil { return ("Declined", .muted) }
        return p.introRequestedAt != nil ? ("Intro requested", .muted) : nil
    }
    func matches(_ q: String) -> Bool {
        let all = [name, blurb, country, pick?.sector, pick?.country].compactMap { $0 } + places + sectors + stages.map(\.stageName)
        return q.split(separator: " ").allSatisfy { word in all.contains { $0.localizedCaseInsensitiveContains(word) } }
    }
}

extension String {
    /// "Fintech, Payments" -> ["Fintech", "Payments"].
    var parts: [String] { split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty } }
}

@MainActor @Observable final class Directory {
    private(set) var startups: [StartupRow] = []
    private(set) var investors: [InvestorRow] = []
    private(set) var ratings: [UUID: ReviewSummary] = [:]
    private(set) var loaded = false
    private(set) var problem: String?

    func load(_ book: Book) async {
        problem = nil
        do {
            if book.role == .investor {
                var all: [StartupRow] = [], page = 1
                while true {
                    let rows: [StartupRow] = try await book.request { [page] in try await API.shared.get("/ratings/startups?page=\(page)&page_size=100") }
                    all += rows; page += 1
                    if rows.count < 100 { break }
                }
                startups = all
            } else {
                investors = try await book.request { try await API.shared.get("/investor-profile/all") }
                let r: [ReviewSummary] = (try? await book.request { try await API.shared.get("/investor-profile/review-summaries") }) ?? []
                ratings = Dictionary(r.map { ($0.investorUserId, $0) }) { a, _ in a }
            }
            loaded = true
        } catch is CancellationError {} catch { problem = error.localizedDescription }
    }

    /// Everyone in the directory and everyone Kevin matched, best fit first.
    func listings(_ book: Book) -> [Listing] {
        let picks = Dictionary((book.picks ?? []).compactMap { p in p.matchedUserId.map { ($0, p) } }) { a, _ in a }
        let requests = Dictionary(book.requests.map { ($0.forUserId, $0) }) { a, _ in a }
        var seen = Set<UUID>()
        var all: [Listing] = startups.filter { seen.insert($0.userId).inserted }.map { s in
            Listing(id: s.userId.path, user: s.userId, name: s.companyName.filled ?? "Unnamed company", blurb: s.oneLiner.filled, country: s.country, logo: s.logoUrl,
                    score: s.angelScore.map { "Angel Score \($0)" }, sectors: (s.sector ?? "").parts, stages: (s.stage ?? "").parts,
                    stars: s.ratingCount > 0 ? s.communityScore : nil, reviews: s.ratingCount, hasDeck: s.pitchDeckUrl.filled != nil, verified: s.verified, pick: picks[s.userId], request: requests[s.userId])
        }
        all += investors.map { i in
            Listing(id: i.userId.path, user: i.userId, name: i.firmName.filled ?? "Independent investor", blurb: i.bio.filled, country: i.country, logo: i.logoUrl,
                    score: i.investorScore.map { "Investor Score \($0.score)" }, sectors: i.sectors ?? [], stages: i.stages ?? [], min: i.ticketSizeMin, max: i.ticketSizeMax,
                    stars: ratings[i.userId]?.avgStars, reviews: ratings[i.userId]?.reviewCount ?? 0, verified: i.verified, countries: i.countries ?? [], pick: picks[i.userId], request: requests[i.userId])
        }
        let listed = Set(all.compactMap(\.user))
        all += (book.picks ?? []).filter { p in p.matchedUserId.map { !listed.contains($0) } ?? true }.map { p in
            Listing(id: "match-\(p.id.path)", user: nil, name: p.name, blurb: p.oneLiner.filled, country: p.country, logo: p.logoUrl,
                    score: p.angelScore.map { "Angel Score \($0)" } ?? p.investorScore.map { "Investor Score \($0.score)" }, sectors: (p.sector ?? "").parts, stages: (p.stage ?? "").parts, pick: p)
        }
        return all.enumerated().sorted { ($1.element.fit ?? -1, $0.offset) < ($0.element.fit ?? -1, $1.offset) }.map(\.element)
    }
}

// MARK: - Browse

struct BrowseView: View {
    @Environment(Book.self) private var book
    @Environment(Session.self) private var session
    @State private var directory = Directory()
    @State private var query = ""
    @State private var mine = false
    @State private var deck = false
    @State private var stage = ""
    @State private var sector = ""
    @State private var country = ""
    @State private var cheque = 0
    @AppStorage("browse-view") private var view = "Cards"
    private static let views = [("Cards", "square.stack"), ("List", "list.bullet"), ("Feed", "text.bubble"), ("By fit", "chart.bar")]
    private static let cheques = [("Any", 0, Int.max), ("Under $100k", 0, 100_000), ("$100k – $1M", 100_000, 1_000_000), ("$1M – $5M", 1_000_000, 5_000_000), ("$5M+", 5_000_000, Int.max)]
    private var founder: Bool { book.role == .founder }
    private var filtering: Bool { mine || deck || !stage.isEmpty || !sector.isEmpty || !country.isEmpty || cheque > 0 || !query.isEmpty }

    var body: some View {
        NavigationStack {
            let all = directory.listings(book)
            let shown = all.filter(fits)
            // Free accounts see two investors besides their matches.
            let locked = founder && session.me?.plan == "Free" ? Set(all.filter { $0.pick == nil && $0.request == nil }.dropFirst(2).map(\.id)) : []
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 14) {
                    header
                    filters(all)
                    if !directory.loaded { Waiting(problem: directory.problem) { await directory.load(book) } }
                    else if shown.isEmpty {
                        VStack(alignment: .leading, spacing: 12) {
                            Text(filtering ? "Nothing matches those filters." : founder ? "No investors yet." : "No startups yet.").foregroundStyle(Color.muted)
                            if filtering { Button("Clear filters", action: clear).buttonStyle(Pill(primary: false)) }
                        }.padding(.top, 20)
                    } else {
                        if let p = directory.problem { Text(p).font(.ui(14)).foregroundStyle(Color.danger) }
                        content(shown.filter { !locked.contains($0.id) })
                        if shown.contains(where: { locked.contains($0.id) }) { Text("The Free plan shows your matches and two more investors.").font(.ui(14)).foregroundStyle(Color.muted) }
                    }
                }.padding(.horizontal, 18).padding(.top, 8).padding(.bottom, 28)
            }
            .background(Color.bg).foregroundStyle(Color.ink).font(.ui(15)).scrollDismissesKeyboard(.interactively)
            .refreshable { async let a: Void = directory.load(book); async let b: Void = book.load(); _ = await (a, b) }
            .topBar()
            .navigationDestination(for: UUID.self) { id in if founder { InvestorPage(id: id) } else { StartupPage(id: id) } }
        }
        .task { if !directory.loaded { await directory.load(book) }; await book.loadIfOld() }
    }

    private func fits(_ l: Listing) -> Bool {
        let c = Self.cheques[cheque]
        return (!mine || l.pick != nil || l.request != nil) && (!deck || l.hasDeck)
            && (stage.isEmpty || l.stages.contains { Options.stage(stage, covers: $0) }) && (sector.isEmpty || l.sectors.contains { Options.sector(sector, covers: $0) })
            && (country.isEmpty || l.places.contains(country))
            && (cheque == 0 || ((l.min != nil || l.max != nil) && (l.min ?? 0) < c.2 && (l.max ?? .max) >= c.1))
            && (query.trimmed.isEmpty || l.matches(query))
    }
    private func clear() { query = ""; mine = false; deck = false; stage = ""; sector = ""; country = ""; cheque = 0 }

    @ViewBuilder private var header: some View {
        HStack {
            Text(founder ? "Browse investors" : "Browse startups").font(.serif(34)); Spacer()
            Menu {
                Picker("View", selection: $view) { ForEach(Self.views, id: \.0) { Label($0.0, systemImage: $0.1).tag($0.0) } }
            } label: { Image(systemName: Self.views.first { $0.0 == view }?.1 ?? "square.stack").frame(width: 44, height: 44) }.accessibilityLabel("View")
        }
        HStack {
            Image(systemName: "magnifyingglass").foregroundStyle(Color.muted)
            TextField("Search name, sector or country", text: $query).autocorrectionDisabled().submitLabel(.search)
            if !query.isEmpty { Button { query = "" } label: { Image(systemName: "xmark.circle.fill").foregroundStyle(Color.muted).frame(width: 32, height: 44) }.accessibilityLabel("Clear search") }
        }.modifier(FieldBox())
    }

    private func filters(_ all: [Listing]) -> some View {
        // One spelling each, in the usual order.
        func unique(_ v: [String]) -> [String] { Array(Dictionary(v.filter { !$0.isEmpty && $0.count <= 28 }.map { ($0.lowercased(), $0) }) { a, _ in a }.values).sorted() }
        // The usual stages and sectors only, and only those someone here has. Search finds the rest.
        let stageList = Options.stages.map(\.stageName).filter { s in all.contains { $0.stages.contains { Options.stage(s, covers: $0) } } }
        let sectorList = Options.sectors.filter { s in all.contains { $0.sectors.contains { Options.sector(s, covers: $0) } } }
        return ScrollView(.horizontal) {
            HStack(spacing: 8) {
                Button { mine.toggle() } label: { FilterPill(text: "Your matches", on: mine) }.accessibilityAddTraits(mine ? .isSelected : [])
                menu("Stage", $stage, stageList)
                menu("Sector", $sector, sectorList)
                menu("Country", $country, unique(all.flatMap(\.places)))
                if founder {
                    Menu { Picker("Cheque size", selection: $cheque) { ForEach(Self.cheques.indices, id: \.self) { Text(Self.cheques[$0].0).tag($0) } } }
                        label: { FilterPill(text: (cheque == 0 ? "Cheque size" : Self.cheques[cheque].0) + " ▾", on: cheque > 0) }
                } else {
                    Button { deck.toggle() } label: { FilterPill(text: "Has deck", on: deck) }.accessibilityAddTraits(deck ? .isSelected : [])
                }
                if filtering { Button("Clear", action: clear).font(.ui(14, "Medium")).frame(minHeight: 40).padding(.horizontal, 6) }
            }.buttonStyle(.plain)
        }.scrollIndicators(.hidden).scrollClipDisabled()
    }
    private func menu(_ title: String, _ value: Binding<String>, _ options: [String]) -> some View {
        Menu {
            Picker(title, selection: value) { Text("Any").tag(""); ForEach(options, id: \.self) { Text($0).tag($0) } }
        } label: { FilterPill(text: (value.wrappedValue.isEmpty ? title : value.wrappedValue) + " ▾", on: !value.wrappedValue.isEmpty) }
    }

    @ViewBuilder private func content(_ rows: [Listing]) -> some View {
        switch view {
        case "List": list(rows)
        case "Feed":
            ForEach(rows) { l in
                link(l) {
                    Card {
                        ListingRow(listing: l)
                        if let why = l.pick?.reasoning.filled { (Text("Kevin · ").foregroundStyle(Color.brandText) + Text(why)).multilineTextAlignment(.leading) }
                        else if let b = l.blurb { Text(b).multilineTextAlignment(.leading).lineLimit(5) }
                    }
                }
            }
        case "By fit":
            group("Strong fit", rows.filter { ($0.fit ?? -1) >= 80 }, .good)
            group("Worth a look", rows.filter { (40..<80).contains($0.fit ?? -1) }, .star)
            group("Outside your fit", rows.filter { (0..<40).contains($0.fit ?? -1) }, .muted)
            group("Not matched yet", rows.filter { $0.fit == nil }, .muted)
        default:
            ForEach(rows) { l in link(l) { ListingCard(listing: l) } }
        }
    }
    @ViewBuilder private func group(_ title: String, _ rows: [Listing], _ color: Color) -> some View {
        if !rows.isEmpty { Eyebrow("\(title) · \(rows.count)", color: color).padding(.top, 8); list(rows) }
    }
    private func list(_ rows: [Listing]) -> some View {
        ForEach(rows) { l in
            link(l) { ListingRow(listing: l).padding(.vertical, 2) }
            Divider().overlay(Color.line)
        }
    }
    @ViewBuilder private func link<V: View>(_ l: Listing, @ViewBuilder _ label: () -> V) -> some View {
        if let id = l.user { NavigationLink(value: id, label: label).buttonStyle(.plain) }
        else if let p = l.pick { Button { book.opened = OpenMatch(p.id) } label: { label() }.buttonStyle(.plain) }
    }
}

struct VerifiedMark: View {
    var body: some View { Image(systemName: "checkmark.seal.fill").font(.system(size: 14)).foregroundStyle(Color.good).accessibilityLabel("Verified") }
}

struct ListingRow: View {
    let listing: Listing
    var body: some View {
        HStack(spacing: 12) {
            Tile(name: listing.name, size: 40, url: listing.logo)
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 5) { Text(listing.name).font(.ui(16, "SemiBold")).lineLimit(1); if listing.verified { VerifiedMark() } }
                Text(listing.status?.text ?? (listing.chips.prefix(2) + [listing.place].compactMap { $0 }).joined(separator: " · ")).font(.ui(13)).foregroundStyle(listing.status?.color ?? .muted).lineLimit(1)
            }
            Spacer(minLength: 8)
            if let c = listing.pick?.criteria { Text(c.short).font(.mono(14)).foregroundStyle(c.color).accessibilityLabel(c.text) }
        }.contentShape(.rect).accessibilityElement(children: .combine)
    }
}

struct ListingCard: View {
    let listing: Listing
    var body: some View {
        Card {
            HStack(spacing: 12) {
                Tile(name: listing.name, url: listing.logo)
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 5) { Text(listing.name).font(.ui(17, "SemiBold")).lineLimit(2).multilineTextAlignment(.leading); if listing.verified { VerifiedMark() } }
                    let line = [listing.place, listing.score].compactMap { $0 }.joined(separator: " · ")
                    if !line.isEmpty { Text(line).font(.ui(13)).foregroundStyle(Color.muted).lineLimit(2).multilineTextAlignment(.leading) }
                }
                Spacer(minLength: 0)
                if let c = listing.pick?.criteria { Chip(c.short, color: c.color).fixedSize().accessibilityLabel(c.text) }
            }
            if let b = listing.blurb { Text(b).multilineTextAlignment(.leading).lineLimit(4) }
            Flow {
                if let s = listing.status { Chip(s.text, color: s.color) }
                ForEach(Array(listing.chips.enumerated()), id: \.offset) { Chip($1) }
                if let s = listing.stars { Chip("★ \(s.oneDecimal) (\(listing.reviews))", color: .star) }
                if listing.hasDeck { Chip("Deck") }
            }
        }.contentShape(.rect)
    }
}

// MARK: - One startup or investor

/// Kevin's match with them, or their request to meet.
struct MatchCard: View {
    @Environment(Book.self) private var book
    let user: UUID
    var body: some View {
        if let r = book.requests.first(where: { $0.forUserId == user }) {
            Card(fill: .feature) {
                Text("They want to connect with you").font(.serif(23))
                Button("Review") { book.opened = OpenMatch(r.id) }.buttonStyle(Pill(wide: true))
            }
        } else if let p = book.picks?.first(where: { $0.matchedUserId == user }) {
            Card(fill: .feature) {
                Eyebrow(p.criteria?.text ?? "Why it fits you", color: .steel)
                if let why = p.reasoning.filled { Text(why).fixedSize(horizontal: false, vertical: true) }
                let open = p.introRequestedAt == nil
                Button(open ? "Introduce us" : p.introAcceptedAt != nil ? "Connected" : p.introPassedAt != nil ? "Declined" : "Intro requested") { book.opened = OpenMatch(p.id) }.buttonStyle(Pill(primary: open, wide: true))
            }
        }
    }
}

struct PageHeader: View {
    let name: String
    let logo: String?
    let meta: [String?]
    var body: some View {
        HStack(alignment: .top, spacing: 14) {
            Tile(name: name, size: 60, url: logo)
            VStack(alignment: .leading, spacing: 4) {
                Text(name).font(.serif(30)).fixedSize(horizontal: false, vertical: true)
                let line = meta.compactMap(\.filled).joined(separator: " · ")
                if !line.isEmpty { Text(line).font(.ui(14)).foregroundStyle(Color.muted) }
            }
        }
    }
}

struct StartupPage: View {
    @Environment(Book.self) private var book
    let id: UUID
    @State private var data: StartupDetail?
    @State private var mine: MyStartupReview?
    @State private var problem: String?
    @State private var reviewing = false
    var body: some View {
        Page {
            if let d = data {
                let p = d.profile
                PageHeader(name: p.companyName.filled ?? "Unnamed company", logo: p.logoUrl, meta: [p.sector, p.stage?.stageName, p.country?.placeName])
                if let o = p.oneLiner.filled { Text(o).font(.ui(17)).fixedSize(horizontal: false, vertical: true) }
                MatchCard(user: id)
                if let u = p.pitchDeckUrl.filled { DeckButton(startup: id, url: u, shown: p.deckPublic ?? true) }
                let links = [("Website", p.website), ("LinkedIn", p.companyLinkedinUrl), ("X", p.companyXUrl), ("GitHub", p.companyGithubUrl)].compactMap { l, u in u.filled?.webURL.map { (l, $0) } }
                if !links.isEmpty { Flow(gap: 8) { ForEach(links, id: \.0) { Link($0.0, destination: $0.1).buttonStyle(Pill(primary: false)) } } }
                if let r = d.angelRating {
                    Card {
                        HStack(alignment: .firstTextBaseline, spacing: 4) { Text("Angel Score").font(.serif(23)); Spacer(); Text(r.score.map(String.init) ?? "–").font(.serif(36)); Text("/100").foregroundStyle(Color.muted) }
                        Text(r.score == nil ? "Not enough answers yet." : "Based on what the founder told us.").font(.ui(14)).foregroundStyle(Color.muted)
                    }
                } else if let a = d.angelScore {
                    Card {
                        HStack(alignment: .firstTextBaseline, spacing: 4) { Text("Angel Score").font(.serif(23)); Spacer(); Text("\(a.score)").font(.serif(36)); Text("/100").foregroundStyle(Color.muted) }
                        ForEach(a.parts, id: \.0) { ScoreRow(label: $0.0, value: Double($0.1), max: 25) }
                    }
                }
                ReviewsCard(title: "Reviews", stars: d.communityScore?.communityScore, count: d.communityScore?.ratingCount ?? 0, reviews: d.reviews.map(\.line))
                if let mine { Button(mine.review == nil ? "Write a review" : "Change your review") { reviewing = true }.buttonStyle(Pill(primary: false, wide: true)) }
            } else { Waiting(problem: problem, retry: load) }
        }
        .navigationBarTitleDisplayMode(.inline)
        .task { await load() }
        .sheet(isPresented: $reviewing) { if let mine { StartupReviewEditor(startup: id, mine: mine) { await load() } } }
    }
    private func load() async {
        problem = nil
        do {
            data = try await book.request { try await API.shared.get("/ratings/startups/\(id.path)") }
            mine = try? await book.request { try await API.shared.get("/ratings/startups/\(id.path)/mine") }
        } catch is CancellationError {}
        catch let e as APIError where e.status == 404 { problem = "This startup isn't listed any more." }
        catch { problem = error.localizedDescription }
    }
}

/// How the reviewer appears: "TLCOM · Investor" or "Verified investor".
struct NameChoice: View {
    let named, hidden: String?
    @Binding var show: Bool
    var body: some View {
        if let named, let hidden, named != hidden {
            Labeled(label: "Show me as") {
                Picker("Show me as", selection: $show) { Text(named).tag(true); Text(hidden).tag(false) }
                    .labelsHidden().padding(.leading, -12).frame(maxWidth: .infinity, alignment: .leading).modifier(FieldBox())
            }
        }
    }
}

struct StartupReviewEditor: View {
    @Environment(Book.self) private var book
    let startup: UUID
    let mine: MyStartupReview
    let done: () async -> Void
    @State private var overall = 0
    @State private var team = 0
    @State private var market = 0
    @State private var traction = 0
    @State private var product = 0
    @State private var comment = ""
    @State private var name = true
    private struct Send: Encodable, Sendable { let overallStars: Int; let teamScore, marketScore, tractionScore, productScore: Int?; let comment: String?; let showName: Bool }
    var body: some View {
        EditSheet(title: "Your review", ready: overall > 0 && comment.count <= 500) {
            func some(_ n: Int) -> Int? { n > 0 ? n : nil }
            let s = Send(overallStars: overall, teamScore: some(team), marketScore: some(market), tractionScore: some(traction), productScore: some(product), comment: comment.trimmed.nonEmpty, showName: name)
            try await book.request { try await API.shared.run("POST", "/ratings/startups/\(startup.path)", s) }
            await done()
        } content: {
            Card {
                Stars(label: "Overall", value: $overall); Divider()
                Stars(label: "Team", value: $team); Stars(label: "Market", value: $market); Stars(label: "Traction", value: $traction); Stars(label: "Product", value: $product)
            }
            LongField("Comment", text: $comment, height: 110)
            if comment.count > 500 { Text("Keep it under 500 characters.").font(.ui(14)).foregroundStyle(Color.danger) }
            NameChoice(named: mine.namedLabel, hidden: mine.hiddenLabel, show: $name)
        }
        .onAppear {
            guard let r = mine.review else { return }
            overall = r.overallStars; team = r.teamScore ?? 0; market = r.marketScore ?? 0; traction = r.tractionScore ?? 0; product = r.productScore ?? 0
            comment = r.comment ?? ""; name = r.label != mine.hiddenLabel
        }
    }
}

struct InvestorPage: View {
    @Environment(Book.self) private var book
    let id: UUID
    @State private var data: InvestorDetail?
    @State private var problem: String?
    @State private var reviewing = false
    var body: some View {
        Page {
            if let d = data { content(d) } else { Waiting(problem: problem, retry: load) }
        }
        .navigationBarTitleDisplayMode(.inline)
        .task { await load() }
        .sheet(isPresented: $reviewing) { if let data { InvestorReviewEditor(investor: id, detail: data) { self.data = $0 } } }
    }
    private func load() async {
        problem = nil
        do { data = try await book.request { try await API.shared.get("/investor-profile/public/\(id.path)") } }
        catch is CancellationError {}
        catch let e as APIError where e.status == 404 { problem = "This investor isn't listed any more." }
        catch { problem = error.localizedDescription }
    }

    @ViewBuilder private func content(_ d: InvestorDetail) -> some View {
        let p = d.profile, li = d.linkedin, based = (d.profile.countries ?? []).map(\.placeName).joined(separator: ", ")
        PageHeader(name: p.firmName.filled ?? "Independent investor", logo: p.logoUrl, meta: [li?.personName, based])
        MatchCard(user: id)
        if let t = p.investmentThesis.filled { Card { Text("Thesis").font(.serif(23)); Text(t).fixedSize(horizontal: false, vertical: true) } }
        if let b = p.bio.filled { Card { Text("About").font(.serif(23)); Text(b).fixedSize(horizontal: false, vertical: true) } }
        let firm = [li?.firmIndustry, li?.firmSize.filled.map { "\($0) people" }, li?.firmFounded.map { "founded \($0)" }, li?.firmHq].compactMap(\.filled).joined(separator: " · ")
        Card {
            Text("What they invest in").font(.serif(23))
            Fact("Stages", (p.stages ?? []).map(\.stageName).joined(separator: ", "))
            Fact("Sectors", (p.sectors ?? []).map(\.sectorName).joined(separator: ", "))
            Fact("Cheque size", chequeSize(p.ticketSizeMin, p.ticketSizeMax))
            Fact("Based in", based)
            Fact("Firm", firm)
            Fact(li?.personName ?? "Partner", li?.headline)
            Fact("Before", li?.career.joined(separator: "\n"))
            Fact("Investor Score", d.investorScore.map { "\($0.score)/100" })
        }
        let team = p.teamMembers.filter { $0.name.filled != nil }
        if !team.isEmpty { Card { Text("Investment team").font(.serif(23)); TeamRows(team: team) } }
        let links = [("Website", p.website), ("Firm LinkedIn", li?.companyUrl), ("LinkedIn", li?.personUrl)].compactMap { l, u in u.filled?.webURL.map { (l, $0) } }
        if !links.isEmpty { Flow(gap: 8) { ForEach(links, id: \.0) { Link($0.0, destination: $0.1).buttonStyle(Pill(primary: false)) } } }
        if d.summary.reviewCount > 0 {
            Card {
                Text("What founders say").font(.serif(23))
                Fact("Responded fast", percent(d.summary.pctRespondedFast)); Fact("Gave useful feedback", percent(d.summary.pctUsefulFeedback))
                Fact("Founder-friendly terms", percent(d.summary.pctFounderFriendly)); Fact("Would pitch again", percent(d.summary.pctWouldPitchAgain))
            }
        }
        ReviewsCard(title: "Reviews", stars: d.summary.avgStars, count: d.summary.reviewCount, reviews: d.reviews.map(\.line))
        if d.canReview { Button(d.reviews.contains(where: \.isMine) ? "Change your review" : "Write a review") { reviewing = true }.buttonStyle(Pill(primary: false, wide: true)) }
        else { Text("You can review this investor once you've connected.").font(.ui(14)).foregroundStyle(Color.muted) }
    }
    private func percent(_ v: Double?) -> String? { v.map { "\(Int($0.rounded()))%" } }
}

struct InvestorReviewEditor: View {
    @Environment(Book.self) private var book
    let investor: UUID
    let detail: InvestorDetail
    let done: (InvestorDetail) -> Void
    @State private var overall = 0
    @State private var fast = false
    @State private var useful = false
    @State private var friendly = false
    @State private var again = false
    @State private var comment = ""
    @State private var name = true
    private struct Send: Encodable, Sendable { let overallStars: Int; let respondedFast, usefulFeedback, founderFriendly, wouldPitchAgain: Bool; let comment: String?; let showName: Bool }
    var body: some View {
        EditSheet(title: "Your review", ready: overall > 0 && comment.count <= 1000) {
            let s = Send(overallStars: overall, respondedFast: fast, usefulFeedback: useful, founderFriendly: friendly, wouldPitchAgain: again, comment: comment.trimmed.nonEmpty, showName: name)
            done(try await book.request { try await API.shared.post("/investor-profile/public/\(investor.path)/review", s) })
        } content: {
            Card { Stars(label: "Overall", value: $overall) }
            Card {
                Toggle("Responded fast", isOn: $fast); Toggle("Gave useful feedback", isOn: $useful)
                Toggle("Founder-friendly terms", isOn: $friendly); Toggle("Would pitch again", isOn: $again)
            }.tint(.brand)
            LongField("Comment", text: $comment, height: 110)
            if comment.count > 1000 { Text("Keep it under 1,000 characters.").font(.ui(14)).foregroundStyle(Color.danger) }
            NameChoice(named: detail.namedLabel, hidden: detail.hiddenLabel, show: $name)
        }
        .onAppear {
            guard let r = detail.reviews.first(where: \.isMine) else { return }
            overall = r.overallStars; fast = r.respondedFast; useful = r.usefulFeedback; friendly = r.founderFriendly; again = r.wouldPitchAgain
            comment = r.comment ?? ""; name = r.showName
        }
    }
}
