import SafariServices
import SwiftUI

// MARK: - What the server sends

/// One of Kevin's matches (GET /kevin-matches).
struct Pick: Decodable, Identifiable, Equatable {
    let id: UUID
    let matchedUserId: UUID?
    let score: Int
    let oneLiner, reasoning, firmName, companyName, stage, sector, country, logoUrl: String?
    let generatedAt: Date
    let firstMatchedAt, introRequestedAt, introAcceptedAt, introPassedAt: Date?
    let angelScore: Int?
    let investorScore: Score?
    struct Score: Decodable, Equatable { let score: Int }
    var name: String { firmName.filled ?? companyName.filled ?? "Match" }
    var isNew: Bool { (firstMatchedAt ?? generatedAt) > .now.addingTimeInterval(-7 * 86400) }
}

/// Someone asked to meet the user (GET /kevin-matches/received-intros).
struct IntroRequest: Decodable, Identifiable, Equatable {
    let id, forUserId: UUID
    let score: Int
    let firmName, companyName, oneLiner, stage, sector, country, logoUrl: String?
    let angelScore: Int?
    let introRequestedAt: Date
    let introAcceptedAt, introPassedAt: Date?
    let ownContact: Bool
    var name: String? { companyName.filled ?? firmName.filled }
}

/// An intro the user asked for, or answered (GET /kevin-matches/deals).
struct Deal: Decodable, Identifiable, Equatable {
    enum Column: Int { case requested, connected, closed }
    let id: UUID
    let status: String
    let requestedAt, updatedAt: Date
    let name, logoUrl, outcome, outcomeReason: String?
    let ownContact: Bool
    let goesOut: Date?

    // What the user told Kevin, and how each reads.
    private static let closing = ["investing": "Invested", "passed": "Passed", "declined": "Passed", "poor_match": "Passed", "no_meeting": "No meeting"]
    private static let open = ["met": "Met", "good_match": "Good fit", "follow_up": "Following up", "not_met_yet": "Not met yet"]
    private static let reasons = ["too_early": "too early", "too_late": "too late", "sector": "sector", "ticket_size": "cheque size", "traction": "traction", "team": "team", "geography": "geography", "not_now": "not now"]

    var column: Column {
        if status == "declined" || status == "passed" || Self.closing[outcome ?? ""] != nil { return .closed }
        return status == "connected" ? .connected : .requested
    }
    /// A message to someone outside metatron, unanswered for two weeks.
    var noReply: Bool { column == .requested && ownContact && goesOut == nil && requestedAt < .now.addingTimeInterval(-14 * 86400) }

    func note(_ other: String) -> String {
        if let goesOut { return "Goes out \(goesOut.formatted(.dateTime.weekday(.wide).day().month(.wide).locale(.english)))" }
        switch column {
        case .requested: return "\(noReply ? "No reply · requested" : "Requested") \(requestedAt.ago)"
        case .connected: return Self.open[outcome ?? ""] ?? "Connected \(updatedAt.ago)"
        case .closed:
            let label = Self.closing[outcome ?? ""] ?? (status == "declined" ? "\(other) declined" : "You passed")
            return [label, Self.reasons[outcomeReason ?? ""]].compactMap { $0 }.joined(separator: " · ")
        }
    }
}

/// The match card (GET /match-page/:id/me), the same one the website shows.
struct MatchPage: Decodable {
    /// The match's own ID: the page may have been opened by a short link.
    let id: UUID?
    struct Card: Decodable {
        let kind, name: String
        let person, headline, location, logoUrl, website, linkedinUrl, personHeadline, personPhoto: String?
        let tags, details, career: [String]
        let score: Int?
        let facts: [[String]]
    }
    struct Contact: Decodable { let email: String; let phone: String? }
    let card: Card
    let side, status: String
    let score: Int?
    let ownContact: Bool
    let why, deckUrl: String?
    let otherUserId: UUID?
    let actions: [String]
    let contact: Contact?
}

// MARK: - Text helpers

extension Optional where Wrapped == String {
    /// Nil when empty or only spaces.
    var filled: String? { self?.trimmingCharacters(in: .whitespacesAndNewlines).nonEmpty }
}
extension String {
    var nonEmpty: String? { isEmpty ? nil : self }
    /// "Seed, Series A, Series B" -> "Seed +2".
    var firstOfList: String {
        let all = split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
        // "Technology (fintech, SaaS)" reads as "Technology +1".
        guard let first = all.first.flatMap({ $0.split(separator: "(").first.map { $0.trimmingCharacters(in: .whitespaces) } }) else { return self }
        return all.count > 1 ? "\(first) +\(all.count - 1)" : first
    }
    /// "NG" -> "Nigeria"; anything longer is already a place name.
    var placeName: String { count == 2 ? Locale.english.localizedString(forRegionCode: uppercased()) ?? self : self }
    /// "pre-seed" -> "Pre-seed", "series-a" -> "Series A".
    var stageName: String {
        guard self == lowercased() else { return self }
        if hasPrefix("pre-series-") { return "Pre-Series " + dropFirst(11).uppercased() }
        if hasPrefix("series-") { return "Series " + dropFirst(7).uppercased() }
        return prefix(1).uppercased() + dropFirst()
    }
    var sectorName: String {
        guard self == lowercased() else { return self }
        return Options.sectors.first { $0.lowercased() == self } ?? prefix(1).uppercased() + dropFirst()
    }
    /// A web address as people type it: "acme.com" -> https://acme.com.
    var webURL: URL? { URL(string: lowercased().hasPrefix("http") ? self : "https://" + self) }
}
extension Locale { static let english = Locale(identifier: "en_GB") } // The app is in English.
extension Date {
    var ago: String {
        let c = Calendar.current
        let days = c.dateComponents([.day], from: c.startOfDay(for: self), to: c.startOfDay(for: .now)).day ?? 0
        return days <= 0 ? "today" : days == 1 ? "yesterday" : days < 30 ? "\(days) days ago" : formatted(.dateTime.day().month().year().locale(.english))
    }
}

// MARK: - The match page

struct OpenMatch: Identifiable, Equatable {
    /// The match's ID, or the code of a short link.
    let id: String
    /// The match in a link Kevin sends: /m/<code>, /m/<id>, or a dashboard link with ?match=<id>.
    init?(url: URL) {
        guard [Config.web.host(), "kevin.metatron.id"].contains(url.host()) else { return nil }
        let parts = url.pathComponents
        let query = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?.first { $0.name == "match" }?.value
        let short = parts.count == 3 && parts[1] == "m"
        let key = short ? parts[2] : query ?? ""
        if let id = UUID(uuidString: key) { self.id = id.path }
        else if short, key.wholeMatch(of: /[A-Za-z0-9]{12}/) != nil { id = key }
        else { return nil }
    }
    init(_ id: UUID) { self.id = id.path }
}

struct MatchSheet: View {
    @Environment(Book.self) private var book
    @Environment(\.dismiss) private var dismiss
    let id: String
    @State private var page: MatchPage?
    @State private var problem: String?
    @State private var busy = false
    @State private var asking = false
    @State private var deck: DeckLink?
    private struct DeckLink: Identifiable { let id: URL }
    private static let reasons = ["Sector", "Stage", "Cheque size", "Region", "Traction", "Not now"]

    var body: some View {
        NavigationStack {
            Group {
                if let page { content(page) }
                else if let problem {
                    VStack(spacing: 14) {
                        Text(problem).foregroundStyle(Color.muted).multilineTextAlignment(.center)
                        Button("Try again") { Task { await load() } }.buttonStyle(Pill(primary: false))
                    }.padding(30).frame(maxHeight: .infinity)
                } else { Loader().frame(maxHeight: .infinity) }
            }
            .font(.ui(15)).frame(maxWidth: .infinity).background(Color.bg).foregroundStyle(Color.ink)
            .toolbar { ToolbarItem(placement: .topBarTrailing) { Button { dismiss() } label: { Image(systemName: "xmark") }.accessibilityLabel("Close") } }
        }
        .task { await load() }
        .sheet(item: $deck) { SafariView(url: $0.id).ignoresSafeArea() }
    }

    private func load() async {
        problem = nil
        do { page = try await book.request { try await API.shared.get("/match-page/\(id)/me") } }
        catch { if page == nil { problem = error.localizedDescription } }
    }

    private func act(_ action: String, _ reason: String? = nil) {
        guard !busy else { return }
        busy = true; problem = nil
        Task {
            do {
                try await book.act(id, action, reason)
                await load()
            } catch { problem = error.localizedDescription }
            busy = false
        }
    }

    private func content(_ p: MatchPage) -> some View {
        Page {
            HStack(spacing: 14) {
                Tile(name: p.card.name, size: 60, url: p.card.logoUrl)
                VStack(alignment: .leading, spacing: 4) {
                    Text(p.card.name).font(.serif(30)).fixedSize(horizontal: false, vertical: true)
                    let meta = (p.card.tags + [p.card.location.filled?.placeName].compactMap { $0 }).joined(separator: " · ")
                    if !meta.isEmpty { Text(meta).font(.ui(14)).foregroundStyle(Color.muted).lineLimit(3) }
                }
            }
            if p.score != nil || p.card.score != nil {
                HStack(spacing: 10) {
                    if let s = p.score { figure("\(s)%", "fit", Pick.color(s)) }
                    if let s = p.card.score { figure("\(s)", p.card.kind == "startup" ? "Angel Score" : "Investor Score", .brandText) }
                }
            }
            if let h = p.card.headline.filled { Text(h).font(.ui(17)).fixedSize(horizontal: false, vertical: true) }
            if let why = p.why.filled {
                Card(fill: .feature) {
                    Eyebrow(!p.ownContact ? "Why it fits you" : p.side == "owner" ? "Your message" : "Their message", color: .steel)
                    Text(why).font(.ui(16)).fixedSize(horizontal: false, vertical: true)
                }
            }
            if p.status == "accepted", let c = p.contact {
                Card {
                    Eyebrow("Contact", color: .good)
                    if let u = URL(string: "mailto:\(c.email)") { Link(c.email, destination: u).frame(minHeight: 32) }
                    if let phone = c.phone, let u = URL(string: "tel:\(phone.filter { $0 == "+" || $0.isNumber })") { Link(phone, destination: u).frame(minHeight: 32) }
                }.font(.ui(16, "Medium"))
            }
            links(p)
            facts(p.card)
            person(p.card)
        }
        .safeAreaInset(edge: .bottom) { bottom(p) }
        .confirmationDialog("What was missing?", isPresented: $asking, titleVisibility: .visible) {
            let action = p.actions.contains("decline") ? "decline" : "pass"
            ForEach(Self.reasons, id: \.self) { r in Button(r) { act(action, r) } }
            Button(action == "pass" ? "Just pass" : "Just decline") { act(action) }
        }
    }

    private func figure(_ value: String, _ label: String, _ color: Color) -> some View {
        VStack(spacing: 2) { Text(value).font(.mono(24)).foregroundStyle(color); Text(label).font(.ui(12)).foregroundStyle(Color.muted) }
            .frame(maxWidth: .infinity).padding(.vertical, 12).background(color.opacity(0.13), in: .rect(cornerRadius: 12))
            .accessibilityElement(children: .combine)
    }

    @ViewBuilder private func facts(_ c: MatchPage.Card) -> some View {
        let rows = c.facts.filter { $0.count == 2 }
        if !rows.isEmpty {
            Card {
                ForEach(rows, id: \.[1]) { f in
                    HStack(alignment: .firstTextBaseline) {
                        Text(f[1].prefix(1).uppercased() + f[1].dropFirst()).foregroundStyle(Color.muted)
                        Spacer()
                        Text(["country", "based in"].contains(f[1]) ? f[0].placeName : f[0]).font(.ui(15, "Medium")).multilineTextAlignment(.trailing)
                    }
                }
            }
        } else if !c.details.isEmpty {
            // Someone outside metatron: only what the match stored.
            Card { ForEach(c.details, id: \.self) { Text($0).foregroundStyle(Color.muted) } }
        }
    }

    @ViewBuilder private func person(_ c: MatchPage.Card) -> some View {
        if let who = c.person.filled?.replacingOccurrences(of: "Founder: ", with: "") {
            Card {
                Eyebrow(c.kind == "startup" ? "Founder" : "You'd meet")
                HStack(alignment: .top, spacing: 12) {
                    if let photo = c.personPhoto, photo != c.logoUrl { Tile(name: who, size: 40, url: photo) }
                    VStack(alignment: .leading, spacing: 4) {
                        Text(who).font(.ui(16, "SemiBold"))
                        if let h = c.personHeadline.filled { Text(h).font(.ui(14)).foregroundStyle(Color.muted) }
                        ForEach(c.career, id: \.self) { Text($0).font(.ui(14)).foregroundStyle(Color.muted) }
                    }
                }
            }
        }
    }

    @ViewBuilder private func links(_ p: MatchPage) -> some View {
        let site = p.card.website.filled?.webURL, linkedin = p.card.linkedinUrl.filled?.webURL
        let deckURL = p.deckUrl.filled.flatMap { URL(string: $0) }
        if site != nil || linkedin != nil || deckURL != nil {
            HStack(spacing: 8) {
                if let deckURL {
                    Button("Deck") {
                        deck = DeckLink(id: deckURL)
                        Task { await book.deckOpened(id, p) }
                    }.buttonStyle(Pill(primary: false))
                }
                if let site { Link("Website", destination: site).buttonStyle(Pill(primary: false)) }
                if let linkedin { Link("LinkedIn", destination: linkedin).buttonStyle(Pill(primary: false)) }
            }
        }
    }

    @ViewBuilder private func bottom(_ p: MatchPage) -> some View {
        let status = ["requested": "Intro requested. Kevin will let you know when they reply.", "accepted": "Intro accepted.", "declined": "Declined.", "passed": "Passed. Kevin will use this for your next matches."][p.status]
        VStack(spacing: 10) {
            if let problem { Text(Bubble.linked(problem, color: .brandText)).font(.ui(14)).foregroundStyle(Color.danger).multilineTextAlignment(.center) }
            if !p.actions.isEmpty {
                HStack {
                    if p.actions.contains("pass") || p.actions.contains("decline") {
                        Button(p.actions.contains("pass") ? "Pass" : "Decline") { asking = true }.buttonStyle(Pill(primary: false))
                    }
                    Button { act(p.actions.contains("intro") ? "intro" : "accept") } label: {
                        if busy { ProgressView().tint(.white) } else { Text(p.actions.contains("intro") ? "Introduce us" : "Accept intro") }
                    }.buttonStyle(Pill(wide: true))
                }.disabled(busy)
            } else if let status {
                Text(status).font(.ui(14, "Medium")).foregroundStyle(p.status == "accepted" ? Color.good : .muted).multilineTextAlignment(.center)
            }
        }
        .frame(maxWidth: .infinity).padding(.horizontal, 18).padding(.vertical, 10).background(Color.bg)
    }
}

extension UUID { var path: String { uuidString.lowercased() } }

/// A web page inside the app (pitch decks).
struct SafariView: UIViewControllerRepresentable {
    let url: URL
    func makeUIViewController(context: Context) -> SFSafariViewController { SFSafariViewController(url: url) }
    func updateUIViewController(_ c: SFSafariViewController, context: Context) {}
}

// MARK: - All matches

struct MatchesView: View {
    @Environment(Book.self) private var book
    var body: some View {
        ScrollView {
            LazyVStack(spacing: 0) {
                ForEach(book.picks ?? []) { p in
                    Button { book.opened = OpenMatch(p.id) } label: { MatchRow(pick: p) }.buttonStyle(.plain)
                    Divider().overlay(Color.line)
                }
            }.padding(.horizontal, 18)
        }
        .background(Color.bg).foregroundStyle(Color.ink).font(.ui(15))
        .navigationTitle("Your matches").navigationBarTitleDisplayMode(.inline)
        .refreshable { await book.load() }
    }
}

struct MatchRow: View {
    let pick: Pick
    var body: some View {
        HStack(spacing: 12) {
            Tile(name: pick.name, size: 40, url: pick.logoUrl)
            VStack(alignment: .leading, spacing: 2) {
                Text(pick.name).font(.ui(16, "SemiBold")).lineLimit(1)
                Text(pick.introRequestedAt != nil ? "Intro requested" : pick.tags.joined(separator: " · ")).font(.ui(13)).foregroundStyle(Color.muted).lineLimit(1)
            }
            Spacer(minLength: 8)
            Text("\(pick.score)%").font(.mono(14)).foregroundStyle(Pick.color(pick.score))
        }.padding(.vertical, 11).contentShape(.rect).accessibilityElement(children: .combine)
    }
}

extension Pick {
    static func color(_ fit: Int) -> Color { fit >= 80 ? .good : .star }
    var tags: [String] { [sector.filled?.firstOfList, stage.filled?.firstOfList.stageName, country.filled?.firstOfList.placeName].compactMap { $0 } }
}

struct MatchTile: View {
    let pick: Pick
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 12) {
                Tile(name: pick.name, url: pick.logoUrl)
                VStack(alignment: .leading, spacing: 2) {
                    Text(pick.name).font(.ui(17, "SemiBold")).lineLimit(1).minimumScaleFactor(0.8)
                    if let s = pick.angelScore.map({ "Angel Score \($0)" }) ?? pick.investorScore.map({ "Investor Score \($0.score)" }) {
                        Text(s).font(.ui(13)).foregroundStyle(Color.muted).lineLimit(1)
                    }
                }
                Spacer(minLength: 0)
                Chip("\(pick.score)%", color: Pick.color(pick.score)).fixedSize()
            }
            Text(pick.reasoning ?? "").font(.ui(15)).lineLimit(4, reservesSpace: true).multilineTextAlignment(.leading)
            HStack(spacing: 6) { ForEach(pick.tags, id: \.self) { Chip($0) } }
        }
        .padding(18).background(Color.card, in: .rect(cornerRadius: 16))
        .overlay(RoundedRectangle(cornerRadius: 16).stroke(Color.line, lineWidth: 1))
        .contentShape(.rect)
    }
}
