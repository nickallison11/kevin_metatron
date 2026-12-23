import SwiftUI

enum Role: Hashable { case founder, investor, connector }

// Sample data for the screens not connected to the backend yet: every
// company, person and number here is made up.
enum Intro { case none, incoming, requested, connected, declined, passed }
enum AppTab: Hashable { case dashboard, browse, network, profile, kevin }

struct Party: Identifiable, Hashable {
    let id: String
    let name, person, title, place, blurb, sector, stage, money, why: String
    let score: Int
    let fit: Int?
    var verified = false
    var stars = 0.0
    var reviews = 0
    var intro: Intro = .none
}

struct Contact: Identifiable, Hashable {
    let id = UUID()
    var name, firm, sector, place: String
    var onMetatron = false
    var status: String? = nil
}

@Observable final class Store {
    let role: Role
    var tab: AppTab = .kevin
    var parties: [Role: [Party]] = [.founder: Sample.investors, .investor: Sample.startups]
    var contacts: [Role: [Contact]] = [.founder: Sample.investorContacts, .investor: Sample.founderContacts]
    init(role: Role) { self.role = role }

    /// The other side of the table for the current role.
    var others: [Party] { parties[role] ?? [] }
    var other: String { role == .founder ? "investor" : "founder" }
    func party(_ id: String) -> Party? { others.first { $0.id == id } }
}

enum Sample {
    static let investors: [Party] = [
        Party(id: "i1", name: "Tidewell Partners", person: "Amara Lindqvist", title: "Partner", place: "Stockholm, Sweden", blurb: "Early cheques for payments and trade infrastructure in growing markets.", sector: "FinTech", stage: "Seed", money: "$250k – $1M", why: "They back seed-stage payments companies, and your 18% monthly growth is above the bar they set in their thesis.", score: 100, fit: 94, verified: true, stars: 4.8, reviews: 6),
        Party(id: "i2", name: "Saltmarsh Capital", person: "Jonas Ferreira", title: "Principal", place: "Lisbon, Portugal", blurb: "Seed fund for software that small businesses use every day.", sector: "SaaS", stage: "Seed", money: "$100k – $500k", why: "Small merchants are their core theme, and your round fits their cheque size.", score: 85, fit: 88, verified: true, stars: 4.3, reviews: 3),
        Party(id: "i3", name: "Lindenhof Angels", person: "Mira Vogel", title: "Lead angel", place: "Vienna, Austria", blurb: "Angel group. Founders backing founders.", sector: "FinTech", stage: "Pre-seed", money: "$25k – $150k", why: "Two of their angels ran payments teams. They could join your round next to a lead.", score: 70, fit: 76, stars: 4.6, reviews: 2),
        Party(id: "i4", name: "Harrow & Pine", person: "Daniel Osei", title: "Managing partner", place: "London, UK", blurb: "Seed and Series A across Africa and Europe.", sector: "FinTech", stage: "Series A", money: "$1M – $5M", why: "They asked to meet you after reading your deck.", score: 90, fit: 82, verified: true, stars: 4.1, reviews: 8, intro: .incoming),
        Party(id: "i5", name: "Open Field Fund", person: "Priya Raman", title: "Partner", place: "Bengaluru, India", blurb: "Inclusive finance, from first cheque onwards.", sector: "FinTech", stage: "Seed", money: "$200k – $800k", why: "Financial access is their whole thesis.", score: 95, fit: 91, verified: true, stars: 4.9, reviews: 11, intro: .connected),
        Party(id: "i6", name: "Copperline Ventures", person: "Lucas Meyer", title: "Associate", place: "Berlin, Germany", blurb: "Climate and energy hardware.", sector: "Climate", stage: "Seed", money: "$500k – $2M", why: "", score: 60, fit: nil),
    ]
    static let startups: [Party] = [
        Party(id: "s1", name: "Kariba Pay", person: "Thandi Moyo", title: "Founder & CEO", place: "Cape Town, South Africa", blurb: "Lets small shops take card payments on any phone.", sector: "FinTech", stage: "Seed", money: "Raising $750k", why: "Seed payments company in a market you know, growing 18% a month with 1,200 paying shops.", score: 82, fit: 93, verified: true, stars: 4.6, reviews: 9),
        Party(id: "s2", name: "Fieldnote", person: "Rafael Duarte", title: "Founder", place: "São Paulo, Brazil", blurb: "Crop records and credit scores for small farms.", sector: "AgriTech", stage: "Pre-seed", money: "Raising $400k", why: "It turns farm records into credit history, close to your financial access thesis.", score: 74, fit: 85, stars: 4.2, reviews: 4),
        Party(id: "s3", name: "Clinic Loop", person: "Aisha Bello", title: "Co-founder", place: "Lagos, Nigeria", blurb: "Bookings and stock for independent clinics.", sector: "HealthTech", stage: "Seed", money: "Raising $600k", why: "Outside your main sector, but the traction and cheque size fit.", score: 79, fit: 71, stars: 4.4, reviews: 5),
        Party(id: "s4", name: "Portside", person: "Minh Tran", title: "CEO", place: "Da Nang, Vietnam", blurb: "Trade finance for small exporters.", sector: "FinTech", stage: "Seed", money: "Raising $1.2M", why: "They'd like to meet you. Your trade background is the reason they gave.", score: 88, fit: 87, verified: true, stars: 4.7, reviews: 7, intro: .incoming),
        Party(id: "s5", name: "Greenmeter", person: "Elena Novak", title: "Founder", place: "Ljubljana, Slovenia", blurb: "Energy savings for older apartment blocks.", sector: "Climate", stage: "Pre-seed", money: "Raising $300k", why: "Small round with early revenue.", score: 68, fit: 64, stars: 4.0, reviews: 2, intro: .requested),
        Party(id: "s6", name: "Studio Ledger", person: "Chloe Martin", title: "Founder", place: "Lyon, France", blurb: "Bookkeeping for creative freelancers.", sector: "SaaS", stage: "Seed", money: "Raising $500k", why: "", score: 71, fit: nil),
    ]
    static let investorContacts = [
        Contact(name: "Helena Strand", firm: "Birchway Capital", sector: "FinTech", place: "Oslo", onMetatron: true),
        Contact(name: "Kwame Adjei", firm: "Adjei Family Office", sector: "Generalist", place: "Accra", status: "Waiting"),
        Contact(name: "Sofia Marchetti", firm: "Ponte Angels", sector: "SaaS", place: "Milan", status: "Connected"),
        Contact(name: "Ben Whitlock", firm: "Whitlock Ventures", sector: "FinTech", place: "London"),
    ]
    static let founderContacts = [
        Contact(name: "Naledi Khumalo", firm: "Shelfwise", sector: "Retail", place: "Durban", onMetatron: true),
        Contact(name: "Tomas Berg", firm: "Volt Harbour", sector: "Climate", place: "Gothenburg", status: "Waiting"),
        Contact(name: "Ines Costa", firm: "Medbridge", sector: "HealthTech", place: "Porto"),
    ]
}

// MARK: - Pieces for the sample screens

struct IntroChip: View {
    let intro: Intro
    var body: some View {
        switch intro {
        case .incoming: Chip("Wants to meet", color: .brandText)
        case .requested: Chip("Requested")
        case .connected: Chip("Connected", color: .good)
        case .declined, .passed: Chip(intro == .passed ? "Passed" : "Declined")
        case .none: EmptyView()
        }
    }
}

struct PartyHeader: View {
    let party: Party
    var body: some View {
        HStack(alignment: .top, spacing: 14) {
            Tile(name: party.name, size: 60)
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 6) {
                    Text(party.name).font(.serif(30)).fixedSize(horizontal: false, vertical: true)
                    if party.verified { Image(systemName: "checkmark.seal.fill").font(.system(size: 15)).foregroundStyle(Color.good).accessibilityLabel("Verified") }
                }
                Text("\(party.person) · \(party.title)").foregroundStyle(Color.muted)
            }
        }
        Text(party.blurb)
    }
}

struct PartyFacts: View {
    let party: Party
    let founder: Bool
    var body: some View {
        Card {
            fact(founder ? "Investor Score" : "Angel Score", "\(party.score)/100")
            if let f = party.fit { fact("Fit", "\(f)%") }
            fact(founder ? "Cheque size" : "The raise", party.money)
            fact("Stage", party.stage); fact("Sector", party.sector); fact("Based in", party.place)
            fact(founder ? "Founder rating" : "Community score", "★ \(party.stars.formatted()) (\(party.reviews))")
        }
    }
    private func fact(_ l: String, _ v: String) -> some View {
        HStack(alignment: .firstTextBaseline) { Text(l).foregroundStyle(Color.muted); Spacer(); Text(v).font(.ui(15, "Medium")).multilineTextAlignment(.trailing) }
    }
}
