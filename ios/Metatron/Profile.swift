import PhotosUI
import SwiftUI

struct ProfileView: View {
    @Environment(Book.self) private var book
    @Environment(\.scenePhase) private var phase
    @Environment(Store.self) private var store

    var body: some View {
        @Bindable var store = store
        NavigationStack {
            Page {
                if book.loaded {
                    if let p = book.problem { Text(p).font(.ui(14)).foregroundStyle(Color.danger) }
                    if book.role == .founder { FounderProfileView(editing: $store.editing) } else { InvestorProfileView(editing: $store.editing) }
                } else { Waiting(problem: book.problem) { await book.load() } }
            }
            .refreshable { await book.load() }
            .topBar()
            .sheet(item: $store.editing) { PartEditor(part: $0) }
        }
        .task(id: phase) { if phase == .active { await book.loadIfOld() } }
    }
}

/// The parts of a profile that open in their own sheet.
enum ProfilePart: Identifiable, Hashable {
    case company, pitch(String), link(String), firm, focus, thesis, about, passMessage, firmTeam
    var id: Self { self }
}

/// Logo, name and the line under it. Tapping the logo changes it.
struct ProfileHeader: View {
    @Environment(Book.self) private var book
    let name, line: String?
    let website: String?
    let edit: () -> Void
    @State private var photo: PhotosPickerItem?
    @State private var picking = false
    @State private var busy = false
    @State private var problem: String?
    var body: some View {
        HStack(alignment: .top, spacing: 14) {
            Menu {
                Button("Choose a photo", systemImage: "photo") { picking = true }
                if website.filled != nil { Button("Use the one on your website", systemImage: "globe") { run { try await book.logoFromWebsite() } } }
            } label: {
                Tile(name: name ?? "?", size: 64, url: book.logo?.logoUrl)
                    .overlay { if busy { ProgressView().frame(width: 64, height: 64).background(Color.bg.opacity(0.7), in: .rect(cornerRadius: 16)) } }
                    .overlay(alignment: .bottomTrailing) {
                        Image(systemName: "pencil").font(.system(size: 11, weight: .bold)).foregroundStyle(.white).frame(width: 22, height: 22).background(Color.brand, in: .circle).offset(x: 5, y: 5)
                    }
            }.disabled(busy).accessibilityLabel("Change logo")
            VStack(alignment: .leading, spacing: 4) {
                Text(name ?? "Add your name").font(.serif(30)).fixedSize(horizontal: false, vertical: true)
                if let line = line.filled { Text(line).foregroundStyle(Color.muted).fixedSize(horizontal: false, vertical: true) }
            }
            Spacer(minLength: 0)
            Button("Edit", action: edit).font(.ui(15, "Medium")).frame(minHeight: 44)
        }
        .photosPicker(isPresented: $picking, selection: $photo, matching: .images)
        .onChange(of: photo) { _, item in
            guard let item else { return }
            photo = nil
            run {
                guard let data = try await item.loadTransferable(type: Data.self), let image = UIImage(data: data), let png = image.logoPNG else {
                    throw APIError(status: 400, message: "Couldn't open that photo. Try another one.")
                }
                try await book.uploadLogo(API.Upload(name: "logo.png", type: "image/png", data: png))
            }
        }
        if let problem { Text(problem).font(.ui(14)).foregroundStyle(Color.danger) }
    }
    private func run(_ work: @escaping () async throws -> Void) {
        busy = true; problem = nil
        Task {
            do { try await work() } catch { problem = error.localizedDescription }
            busy = false
        }
    }
}

extension UIImage {
    /// Small enough for the server (2 MB), with see-through parts kept.
    var logoPNG: Data? {
        for side in [800.0, 400] {
            let k = min(1, side / max(size.width, size.height))
            let format = UIGraphicsImageRendererFormat()
            format.scale = 1
            let to = CGSize(width: size.width * k, height: size.height * k)
            let png = UIGraphicsImageRenderer(size: to, format: format).pngData { _ in draw(in: CGRect(origin: .zero, size: to)) }
            if png.count < 2_000_000 { return png }
        }
        return nil
    }
}

/// A card with a title and an Edit button.
struct PartCard<Content: View>: View {
    let title: String
    let edit: () -> Void
    @ViewBuilder var content: Content
    var body: some View {
        Card {
            HStack {
                Text(title).font(.serif(23)); Spacer()
                Button("Edit", action: edit).font(.ui(15, "Medium")).frame(minHeight: 44).accessibilityLabel("Edit \(title)")
            }
            content
        }
    }
}

// MARK: - Founder

struct FounderProfileView: View {
    @Environment(Book.self) private var book
    @Binding var editing: ProfilePart?

    var body: some View {
        let s = book.startup
        ProfileHeader(name: s?.companyName.filled, line: s?.oneLiner, website: s?.website) { editing = .company }
        ForEach(book.deckRequests) { DeckRequestCard(request: $0) }
        DeckCard()
        if let e = book.extras, e.angelScore != nil || !e.missing.isEmpty { score(e) }
        PartCard(title: "Company") { editing = .company } content: {
            Fact("Legal name", s?.legalName)
            Fact("Stage", s?.stage.filled?.stageName)
            Fact("Sector", s?.sector)
            Fact("Country", s?.country.filled?.placeName)
            Fact("Website", s?.website)
            if [s?.stage, s?.sector, s?.country, s?.website].allSatisfy({ $0.filled == nil }) { Text("Stage, sector, country and website.").foregroundStyle(Color.muted) }
        }
        Text("Pitch").font(.serif(27)).padding(.top, 6)
        Text("\(Pitch.sections.count - book.missing.count) of \(Pitch.sections.count) sections ready").font(.ui(14)).foregroundStyle(Color.muted)
        ForEach(Pitch.sections, id: \.key) { section($0.key, $0.label) }
    }

    private func score(_ e: FounderExtras) -> some View {
        Card {
            HStack(alignment: .firstTextBaseline) { Text("Angel Score").font(.serif(23)); Spacer(); Text(e.angelScore.map(String.init) ?? "–").font(.serif(36)) }
            Flow(gap: 8) {
                ForEach(e.missing.filter { ExtraLink.all[$0.id] != nil }) { m in
                    Button { editing = .link(m.id) } label: { FilterPill(text: "\(ExtraLink.all[m.id]!.label) +\(m.points)", on: false) }.buttonStyle(.plain)
                }
            }
            ForEach(ExtraLink.order.filter { e.value($0) != nil }, id: \.self) { id in
                HStack {
                    Text(ExtraLink.all[id]!.label).foregroundStyle(Color.muted); Spacer()
                    Text(e.value(id)!.replacingOccurrences(of: "https://", with: "").replacingOccurrences(of: "www.", with: "")).lineLimit(1).truncationMode(.middle)
                    Button("Edit") { editing = .link(id) }.font(.ui(14, "Medium")).frame(minHeight: 44).accessibilityLabel("Edit \(ExtraLink.all[id]!.label)")
                }
            }
        }
    }

    private func section(_ key: String, _ label: String) -> some View {
        let fields = PitchText.fields[key] ?? []
        let p = book.pitch
        let filled = fields.filter { p?[keyPath: $0.path].filled != nil }
        let team = (p?.teamMembers ?? []).filter { $0.name.filled != nil }
        return PartCard(title: label) { editing = .pitch(key) } content: {
            if key == "team" { TeamRows(team: team) }
            ForEach(filled, id: \.label) { f in
                VStack(alignment: .leading, spacing: 4) {
                    if fields.count > 1 || key == "team" { Text(f.label).font(.ui(13, "Medium")).foregroundStyle(Color.muted) }
                    let text = p?[keyPath: f.path] ?? ""
                    Text(f.path == \.incorporationCountry ? text.placeName : text).fixedSize(horizontal: false, vertical: true)
                }
            }
            // What's still open in a section that has something in it.
            if !(filled.isEmpty && team.isEmpty) {
                ForEach(fields.filter { p?[keyPath: $0.path].filled == nil }, id: \.label) { f in
                    VStack(alignment: .leading, spacing: 0) {
                        Text(f.label).font(.ui(13, "Medium")).foregroundStyle(Color.muted)
                        Button("Add") { editing = .pitch(key) }.font(.ui(15, "Medium")).frame(minHeight: 44).accessibilityLabel("Add: \(f.label)")
                    }
                }
            }
            if filled.isEmpty && team.isEmpty { Button("Add \(label == "Team" ? "your team" : label.lowercased())") { editing = .pitch(key) }.font(.ui(15, "Medium")).frame(minHeight: 44) }
        }
    }
}

enum PitchText {
    struct Item { let label: String; let path: KeyPath<Pitch, String?>; let set: WritableKeyPath<Book.PitchChange, String?>; var short = false }
    static let fields: [String: [Item]] = [
        "overview": [Item(label: "What does the company do?", path: \.description, set: \.description)],
        "problem": [Item(label: "The problem", path: \.problem, set: \.problem), Item(label: "Our solution", path: \.solution, set: \.solution),
                    Item(label: "Competitors, and what makes you different", path: \.competitors, set: \.competitors)],
        "market": [Item(label: "Market size", path: \.marketSize, set: \.marketSize), Item(label: "Why now?", path: \.whyNow, set: \.whyNow), Item(label: "Business model", path: \.businessModel, set: \.businessModel)],
        "traction": [Item(label: "What have you achieved so far?", path: \.traction, set: \.traction),
                     Item(label: "What got done in the last 3 months?", path: \.progress, set: \.progress)],
        "raise": [Item(label: "Raising", path: \.fundingAsk, set: \.fundingAsk, short: true), Item(label: "Incorporated in", path: \.incorporationCountry, set: \.incorporationCountry, short: true)],
        "funds": [Item(label: "Where will the money go?", path: \.useOfFunds, set: \.useOfFunds)],
        "team": [Item(label: "What did the founders do before this?", path: \.teamBackground, set: \.teamBackground)],
    ]
}

/// The founder's links that count towards the Angel Score.
enum ExtraLink {
    static let order = ["name", "linkedin", "company_linkedin", "x", "github"]
    static let all: [String: (label: String, hint: String)] = [
        "name": ("Your name", ""), "linkedin": ("Your LinkedIn", "linkedin.com/in/…"), "company_linkedin": ("Company LinkedIn", "linkedin.com/company/…"),
        "x": ("X", "x.com/…"), "github": ("GitHub", "github.com/…"),
    ]
}
extension FounderExtras {
    func value(_ id: String) -> String? {
        switch id {
        case "name": founderName.filled
        case "linkedin": founderLinkedin.filled
        case "company_linkedin": companyLinkedin.filled
        case "x": companyX.filled
        default: companyGithub.filled
        }
    }
}

// MARK: - Investor

struct InvestorProfileView: View {
    @Environment(Book.self) private var book
    @Environment(Session.self) private var session
    @Binding var editing: ProfilePart?
    @State private var reviews: InvestorDetail?

    var body: some View {
        let p = book.investor
        ProfileHeader(name: p?.firmName.filled ?? session.me?.name, line: session.me?.name.contains("@") == true ? nil : session.me?.name, website: p?.website) { editing = .firm }
        PartCard(title: "Thesis") { editing = .thesis } content: { text(p?.investmentThesis, "Add your thesis so Kevin can match you.") }
        PartCard(title: "What you invest in") { editing = .focus } content: {
            if (p?.stages ?? []).isEmpty, (p?.sectors ?? []).isEmpty, (p?.geographies ?? []).isEmpty, p?.ticketSizeMin == nil, p?.ticketSizeMax == nil { Text("Add your stages, sectors, regions and cheque size.").foregroundStyle(Color.muted) }
            Fact("Stages", (p?.stages ?? []).map(\.stageName).joined(separator: ", "))
            Fact("Sectors", (p?.sectors ?? []).map(\.sectorName).joined(separator: ", "))
            Fact("Where you invest", (p?.geographies ?? []).joined(separator: ", "))
            Fact("Cheque size", chequeSize(p?.ticketSizeMin, p?.ticketSizeMax))
            Fact("Based in", (p?.countries ?? []).map(\.placeName).joined(separator: ", "))
        }
        PartCard(title: "About you") { editing = .about } content: { text(p?.bio, "Add a few lines about you.") }
        PartCard(title: "Investment team") { editing = .firmTeam } content: {
            let team = (p?.teamMembers ?? []).filter { $0.name.filled != nil }
            if team.isEmpty { Text("Add the people founders will meet.").foregroundStyle(Color.muted) } else { TeamRows(team: team) }
        }
        PartCard(title: "Firm details") { editing = .firm } content: {
            Fact("Website", p?.website)
            Fact("LinkedIn", p?.linkedinUrl)
            Fact("Accredited", p?.isAccredited == true ? "Yes" : "No")
        }
        if session.me?.isBasic == true || session.me?.isPro == true {
            PartCard(title: "Pass message") { editing = .passMessage } content: {
                Text("Sent when you decline.").font(.ui(14)).foregroundStyle(Color.muted)
                if let t = p?.passMessageTemplate.filled { Text(t) }
            }
        }
        if let s = p?.investorScore { InvestorScoreCard(score: s) }
        if let r = reviews { ReviewsCard(title: "What founders say about you", stars: r.summary.avgStars, count: r.summary.reviewCount, reviews: r.reviews.map(\.line)) }
        Color.clear.frame(height: 0).task {
            guard let id = session.me?.id else { return }
            reviews = try? await book.request { try await API.shared.get("/investor-profile/public/\(id.path)") }
        }
    }
    @ViewBuilder private func text(_ t: String?, _ empty: String) -> some View {
        if let t = t.filled { Text(t).fixedSize(horizontal: false, vertical: true) } else { Text(empty).foregroundStyle(Color.muted) }
    }
}

struct InvestorScoreCard: View {
    let score: InvestorScore
    var body: some View {
        Card {
            HStack(alignment: .firstTextBaseline) { Text("Investor Score").font(.serif(23)); Spacer(); Text("\(score.score)").font(.serif(36)); Text("/100").foregroundStyle(Color.muted) }
            ForEach(score.parts ?? [], id: \.id) { p in
                HStack {
                    Image(systemName: p.done ? "checkmark.circle.fill" : "circle").foregroundStyle(p.done ? Color.good : .muted).accessibilityLabel(p.done ? "Done" : "Missing")
                    Text(p.label); Spacer(); Text(p.done ? "\(p.points)" : "+\(p.points)").font(.mono(13)).foregroundStyle(Color.muted)
                }
            }
        }
    }
}

// MARK: - Editing one part

struct PartEditor: View {
    let part: ProfilePart
    var body: some View {
        switch part {
        case .company: CompanyEditor()
        case .pitch(let key): PitchEditor(key: key)
        case .link(let id): LinkEditor(id: id)
        default: InvestorEditor(part: part)
        }
    }
}

struct CompanyEditor: View {
    @Environment(Book.self) private var book
    @State private var p = StartupProfile()
    var body: some View {
        EditSheet(title: "Company", ready: p.companyName.filled != nil) {
            let new = p
            try await book.saveStartup {
                $0.companyName = new.companyName.filled; $0.legalName = new.legalName.filled; $0.oneLiner = new.oneLiner.filled
                $0.stage = new.stage.filled; $0.sector = new.sector.filled; $0.country = new.country.filled; $0.website = new.website.filled
            }
            // The server looks for a logo on a new website.
            if book.logo?.logoUrl.filled == nil, new.website.filled != nil {
                Task { try? await Task.sleep(for: .seconds(6)); try? await book.reloadLogo() }
            }
        } content: {
            Field("Company name", text: $p.companyName.text)
            Field("One line about it", text: $p.oneLiner.text)
            Field("Website", text: $p.website.text, hint: "example.com", kind: .web)
            WebsiteFill(path: "/profile/website-fill", website: p.website) { (f: StartupProfile) in
                if let v = f.companyName.filled { p.companyName = v }
                if let v = f.oneLiner.filled { p.oneLiner = v }
                if let v = f.stage.filled { p.stage = v }
                if let v = f.sector.filled { p.sector = v }
                if let v = f.country.filled { p.country = v }
            }
            Choices(label: "Stage", options: Options.stages, chosen: Binding { p.stage.filled.map { [$0] } ?? [] } set: { p.stage = $0.first }, one: true)
            Field("Sector", text: $p.sector.text, hint: "Fintech, Payments")
            CountryField(label: "Country", code: $p.country.text)
            Field("Legal name", text: $p.legalName.text)
        }
        .onAppear { p = book.startup ?? StartupProfile() }
    }
}

extension Optional where Wrapped == String {
    /// For text fields: nothing reads as empty.
    var text: String { get { self ?? "" } set { self = newValue } }
}

/// Kevin reads the website and fills the form; nothing is saved until Save.
struct WebsiteFill<Found: Decodable & Sendable>: View {
    @Environment(Book.self) private var book
    @Environment(Session.self) private var session
    let path: String
    let website: String?
    let use: (Found) -> Void
    @State private var busy = false
    @State private var note: String?
    private struct Answer: Decodable { let found: Found }
    var body: some View {
        if session.me?.isBasic == true || session.me?.isPro == true {
            Button {
                guard let site = website.filled else { return }
                busy = true; note = nil
                Task {
                    do {
                        let a: Answer = try await book.request { try await API.shared.post(path, ["website": site]) }
                        use(a.found); note = "Filled in from your website. Check it, then save."
                    } catch { note = error.localizedDescription }
                    busy = false
                }
            } label: { if busy { ProgressView() } else { Text("Fill from website") } }
                .buttonStyle(Pill(primary: false, wide: true)).disabled(busy || website.filled == nil)
            if let note { Text(note).font(.ui(14)).foregroundStyle(Color.muted) }
        }
    }
}

struct PitchEditor: View {
    @Environment(Book.self) private var book
    let key: String
    @State private var texts: [String] = []
    @State private var team: [TeamDraft] = []
    private var fields: [PitchText.Item] { PitchText.fields[key] ?? [] }
    private func saved(_ f: PitchText.Item) -> String { book.pitch?[keyPath: f.path] ?? "" }
    /// The server keeps the old text when a field is sent empty.
    private var emptied: Bool { zip(fields, texts).contains { !saved($0).trimmed.isEmpty && $1.trimmed.isEmpty } }

    var body: some View {
        EditSheet(title: Pitch.sections.first { $0.key == key }?.label ?? "Pitch",
                  ready: !emptied && (key == "team" || texts.contains { !$0.trimmed.isEmpty })) {
            var c = Book.PitchChange()
            for (f, t) in zip(fields, texts) where t.trimmed != saved(f).trimmed { c[keyPath: f.set] = t.trimmed }
            if key == "team" { c.teamMembers = team.compactMap(\.member) }
            try await book.savePitch(c)
        } content: {
            if key == "team" { TeamEditor(team: $team) }
            ForEach(Array(texts.indices), id: \.self) { i in
                if fields[i].short { Field(fields[i].label, text: $texts[i]) } else { LongField(fields[i].label, text: $texts[i]) }
            }
            if emptied { Text("This can be changed, but not left empty.").font(.ui(14)).foregroundStyle(Color.muted) }
        }
        .onAppear {
            texts = fields.map(saved)
            team = (book.pitch?.teamMembers ?? []).map(TeamDraft.init)
            if team.isEmpty { team = [TeamDraft()] }
        }
    }
}

struct LinkEditor: View {
    @Environment(Book.self) private var book
    let id: String
    @State private var value = ""
    var body: some View {
        let link = ExtraLink.all[id]!
        EditSheet(title: link.label, ready: value.trimmed != (book.extras?.value(id) ?? "")) { try await book.saveLink(id, value.trimmed) } content: {
            Field(link.label, text: $value, hint: link.hint, kind: id == "name" ? .text : .web)
        }
        .onAppear { value = book.extras?.value(id) ?? "" }
        .presentationDetents([.medium])
    }
}

struct InvestorEditor: View {
    @Environment(Book.self) private var book
    let part: ProfilePart
    @State private var p = InvestorProfile()
    @State private var team: [TeamDraft] = []
    @State private var found: InvestorProfile?
    private var title: String {
        switch part {
        case .thesis: "Thesis"
        case .about: "About you"
        case .focus: "What you invest in"
        case .firmTeam: "Investment team"
        case .passMessage: "Pass message"
        default: "Firm details"
        }
    }
    private var chequeOK: Bool { if let a = p.ticketSizeMin, let b = p.ticketSizeMax { a <= b } else { true } }
    var body: some View {
        EditSheet(title: title, ready: chequeOK) {
            let new = p, people = team.compactMap(\.member)
            try await book.saveInvestor {
                switch part {
                case .thesis: $0.investmentThesis = new.investmentThesis.filled
                case .about: $0.bio = new.bio.filled
                case .passMessage: $0.passMessageTemplate = new.passMessageTemplate.filled
                case .firmTeam: $0.teamMembers = people
                case .focus:
                    $0.stages = new.stages; $0.sectors = new.sectors
                    $0.countries = new.countries ?? []; $0.country = new.countries?.first
                    $0.geographies = new.geographies ?? []
                    $0.ticketSizeMin = new.ticketSizeMin; $0.ticketSizeMax = new.ticketSizeMax
                default:
                    $0.firmName = new.firmName.filled; $0.website = new.website.filled
                    $0.linkedinUrl = new.linkedinUrl.filled; $0.isAccredited = new.isAccredited ?? false
                    if let f = found {
                        $0.investmentThesis = f.investmentThesis.filled ?? $0.investmentThesis; $0.bio = f.bio.filled ?? $0.bio
                        $0.sectors = f.sectors ?? $0.sectors; $0.stages = f.stages ?? $0.stages
                        if let c = f.country.filled, $0.countries?.contains(c) != true { $0.countries = ($0.countries ?? []) + [c]; $0.country = $0.countries?.first }
                        $0.ticketSizeMin = f.ticketSizeMin ?? $0.ticketSizeMin; $0.ticketSizeMax = f.ticketSizeMax ?? $0.ticketSizeMax
                    }
                }
            }
        } content: { fields }
        .onAppear {
            p = book.investor ?? InvestorProfile()
            team = (p.teamMembers ?? []).map(TeamDraft.init)
            if team.isEmpty { team = [TeamDraft()] }
        }
    }
    @ViewBuilder private var fields: some View {
        switch part {
        case .thesis: LongField("What do you invest in, and why?", text: $p.investmentThesis.text, height: 220)
        case .about: LongField("About you", text: $p.bio.text, height: 180)
        case .passMessage:
            LongField("Sent when you decline", text: $p.passMessageTemplate.text, height: 200)
            Text("{company} and {firm} are filled in for you.").font(.ui(14)).foregroundStyle(Color.muted)
        case .firmTeam: TeamEditor(team: $team)
        case .focus:
            Choices(label: "Stages", options: Options.stages, chosen: Binding { p.stages ?? [] } set: { p.stages = $0 })
            Choices(label: "Sectors", options: Options.sectors, chosen: Binding { p.sectors ?? [] } set: { p.sectors = $0 })
            PlacesField(label: "Where do you invest?", chosen: Binding { p.geographies ?? [] } set: { p.geographies = $0 })
            MoneyField(label: "Cheque from (USD)", amount: $p.ticketSizeMin)
            MoneyField(label: "Cheque up to (USD)", amount: $p.ticketSizeMax)
            if !chequeOK { Text("The first amount should be the smaller one.").font(.ui(14)).foregroundStyle(Color.danger) }
            CountriesField(label: "Based in", codes: Binding { p.countries ?? [] } set: { p.countries = $0 })
        default:
            Field("Firm name", text: $p.firmName.text)
            Field("Website", text: $p.website.text, hint: "example.com", kind: .web)
            WebsiteFill(path: "/investor-profile/website-fill", website: p.website) { (f: InvestorProfile) in
                if let n = f.firmName.filled { p.firmName = n }
                found = f
            }
            if let f = found {
                Card(fill: .feature) {
                    HStack { Eyebrow("Also saved from your website", color: .steel); Spacer(); Button("Leave out") { found = nil }.font(.ui(14, "Medium")).frame(minHeight: 44) }
                    if let t = f.investmentThesis.filled { Text(t) }
                    if let t = f.bio.filled { Text(t) }
                    Fact("Stages", (f.stages ?? []).map(\.stageName).joined(separator: ", "))
                    Fact("Sectors", (f.sectors ?? []).joined(separator: ", "))
                    Fact("Cheque size", chequeSize(f.ticketSizeMin, f.ticketSizeMax))
                    Fact("Based in", f.country.filled?.placeName)
                }
            }
            Field("Your LinkedIn", text: $p.linkedinUrl.text, hint: "linkedin.com/in/…", kind: .web)
            Toggle("Accredited investor", isOn: Binding { p.isAccredited ?? false } set: { p.isAccredited = $0 }).tint(.brand)
        }
    }
}
