import SwiftUI

struct DashboardView: View {
    @Environment(Store.self) private var store
    private var founder: Bool { store.role == .founder }
    private var greeting: String {
        let h = Calendar.current.component(.hour, from: .now)
        return h < 12 ? "Good morning" : h < 18 ? "Good afternoon" : "Good evening"
    }
    var body: some View {
        NavigationStack {
            Page {
                (Text("\(greeting), ").font(.serif(36)) + Text(founder ? "Thandi" : "Amara").font(.serif(36, italic: true)).foregroundStyle(Color.steel))
                    .fixedSize(horizontal: false, vertical: true)
                nextStep
                spotlight
                if !store.deals.isEmpty { deals }
                if founder { pitch; angel; community; deckViews; share } else { profile }
            }
            .topBar(sample: true)
        }
    }

    @ViewBuilder private var nextStep: some View {
        if let r = store.requests.first {
            Card(fill: .feature) {
                Eyebrow("Next step from Kevin", color: .steel)
                Text("\(r.name) wants to connect with you").font(.serif(27)).fixedSize(horizontal: false, vertical: true)
                Text("Reply within 48 hours to keep momentum.").foregroundStyle(Color.muted)
                Button("Review") { store.opened = r }.buttonStyle(Pill())
            }
        } else {
            Card(fill: .feature) {
                Eyebrow("Next step from Kevin", color: .steel)
                Text(founder ? "Add how you'll use the money" : "Two new founders fit your thesis").font(.serif(27))
                Button(founder ? "Open profile" : "Ask Kevin") { store.tab = founder ? .profile : .kevin }.buttonStyle(Pill())
            }
        }
    }

    @ViewBuilder private var spotlight: some View {
        HStack {
            Text("Top matches").font(.serif(25))
            Spacer()
            Button("See all") { store.tab = .browse }.font(.ui(15, "Medium")).frame(minHeight: 44)
        }
        if store.spotlight.isEmpty {
            Card { Text("Kevin brings new matches every week.").foregroundStyle(Color.muted) }
        } else {
            ScrollView(.horizontal) {
                HStack(spacing: 12) {
                    ForEach(store.spotlight) { p in
                        Button { store.opened = p } label: { MatchTile(party: p) }.buttonStyle(.plain)
                            .containerRelativeFrame(.horizontal) { w, _ in w * 0.88 }
                    }
                }.scrollTargetLayout()
            }
            .scrollIndicators(.hidden).scrollTargetBehavior(.viewAligned).scrollClipDisabled()
        }
    }

    private var deals: some View {
        Card {
            Text(founder ? "Your intros" : "Your deals").font(.serif(23))
            ForEach(store.deals) { d in
                Button { store.opened = d } label: {
                    HStack(spacing: 12) {
                        Tile(name: d.name, size: 38)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(d.name).font(.ui(15, "SemiBold"))
                            Text(d.person).font(.ui(13)).foregroundStyle(Color.muted)
                        }
                        Spacer()
                        IntroChip(intro: d.intro)
                    }.contentShape(.rect)
                }.buttonStyle(.plain)
            }
        }
    }

    private var pitch: some View {
        Card {
            HStack { Text("Your pitch").font(.serif(23)); Spacer(); Text("6/7").font(.mono(13)).foregroundStyle(Color.muted) }
            HStack(spacing: 5) { ForEach(0..<7) { i in Capsule().fill(i < 6 ? Color.brand : .tint).frame(height: 5) } }
            HStack {
                Text("Missing: use of funds").foregroundStyle(Color.muted)
                Spacer()
                Button("Add it") { store.tab = .profile }.font(.ui(15, "SemiBold")).frame(minHeight: 32)
            }
        }
    }
    private var angel: some View {
        Card {
            HStack(alignment: .firstTextBaseline, spacing: 4) {
                Text("Angel Score").font(.serif(23)); Spacer()
                Text("82").font(.serif(40)); Text("/100").foregroundStyle(Color.muted)
            }
            ScoreRow(label: "Team", value: 86); ScoreRow(label: "Market", value: 81)
            ScoreRow(label: "Traction", value: 88); ScoreRow(label: "Pitch", value: 73)
        }
    }
    private var community: some View {
        Card {
            HStack { Text("Community score").font(.serif(23)); Spacer(); Label("4.6", systemImage: "star.fill").font(.ui(15, "SemiBold")).foregroundStyle(Color.star) }
            ScoreRow(label: "Team", value: 4.8, max: 5, color: .star); ScoreRow(label: "Product", value: 4.4, max: 5, color: .star)
            Divider()
            Text("“Clear problem, and the team ships fast.”").font(.serif(19, italic: true))
            Text("Investor · 3 days ago").font(.ui(13)).foregroundStyle(Color.muted)
        }
    }
    private var deckViews: some View {
        Card {
            HStack { Text("Who viewed your deck").font(.serif(23)); Spacer(); Text("4 in 30 days").font(.ui(13)).foregroundStyle(Color.muted) }
            ForEach([("Harrow & Pine", "Today"), ("Open Field Fund", "4d ago"), ("Anonymous visitor", "9d ago")], id: \.0) { v in
                HStack { Text(v.0); Spacer(); Text(v.1).foregroundStyle(Color.muted) }
            }
        }
    }
    private var share: some View {
        ShareLink(item: "Kariba Pay on metatron (sample)") { Label("Share your startup", systemImage: "square.and.arrow.up") }
            .buttonStyle(Pill(primary: false, wide: true))
    }
    private var profile: some View {
        Card {
            HStack { Text("Profile").font(.serif(23)); Spacer(); Text("5/6").font(.mono(13)).foregroundStyle(Color.muted) }
            HStack(spacing: 5) { ForEach(0..<6) { i in Capsule().fill(i < 5 ? Color.brand : .tint).frame(height: 5) } }
            HStack {
                Text("Missing: logo").foregroundStyle(Color.muted); Spacer()
                Button("Add it") { store.tab = .profile }.font(.ui(15, "SemiBold")).frame(minHeight: 32)
            }
        }
    }
}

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

struct MatchTile: View {
    let party: Party
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 12) {
                Tile(name: party.name)
                VStack(alignment: .leading, spacing: 2) {
                    Text(party.name).font(.ui(17, "SemiBold")).lineLimit(1).minimumScaleFactor(0.8)
                    Text(party.place).font(.ui(13)).foregroundStyle(Color.muted).lineLimit(1)
                }
                Spacer(minLength: 0)
                if let fit = party.fit { Chip("\(fit)%", color: .good).fixedSize() }
            }
            Text(party.why).font(.ui(15)).lineLimit(3, reservesSpace: true).multilineTextAlignment(.leading)
            HStack(spacing: 6) { Chip(party.sector); Chip(party.stage); Chip(party.money) }
        }
        .padding(18).background(Color.card, in: .rect(cornerRadius: 16))
        .overlay(RoundedRectangle(cornerRadius: 16).stroke(Color.line, lineWidth: 1))
        .contentShape(.rect)
    }
}

// MARK: - The match card, opened from anywhere

struct MatchSheet: View {
    @Environment(Store.self) private var store
    @Environment(\.dismiss) private var dismiss
    let id: String
    @State private var asking = false
    var body: some View {
        if let p = store.party(id) {
            NavigationStack {
                Page {
                    PartyHeader(party: p)
                    if !p.why.isEmpty {
                        Card(fill: .feature) { Eyebrow("Why it fits you", color: .steel); Text(p.why).font(.serif(21)).fixedSize(horizontal: false, vertical: true) }
                    }
                    if p.intro == .connected {
                        Card {
                            Eyebrow("Contact", color: .good)
                            Text(p.person).font(.ui(17, "SemiBold"))
                            Text("name@example.com").foregroundStyle(Color.muted)
                            Text("+00 000 000 000").foregroundStyle(Color.muted)
                        }
                    }
                    PartyFacts(party: p, founder: store.role == .founder)
                }
                .safeAreaInset(edge: .bottom) { actions(p).padding(.horizontal, 18).padding(.vertical, 10).background(Color.bg) }
                .toolbar { ToolbarItem(placement: .topBarTrailing) { Button { dismiss() } label: { Image(systemName: "xmark") }.accessibilityLabel("Close") } }
                .confirmationDialog("What was missing?", isPresented: $asking, titleVisibility: .visible) {
                    ForEach(["Sector", "Stage", "Cheque size", "Region", "Traction", "Not now"], id: \.self) { r in
                        Button(r) { store.set(id, p.intro == .incoming ? .declined : .passed) }
                    }
                }
            }
        }
    }
    @ViewBuilder private func actions(_ p: Party) -> some View {
        switch p.intro {
        case .none where p.fit != nil:
            HStack { Button("Pass") { asking = true }.buttonStyle(Pill(primary: false)); Button("Introduce us") { store.set(id, .requested) }.buttonStyle(Pill(wide: true)) }
        case .none: Text("Kevin hasn't matched you with them yet.").font(.ui(14)).foregroundStyle(Color.muted).frame(maxWidth: .infinity)
        case .incoming:
            HStack { Button("Decline") { asking = true }.buttonStyle(Pill(primary: false)); Button("Accept intro") { store.set(id, .connected) }.buttonStyle(Pill(wide: true)) }
        case .requested: Text("Intro requested. Kevin will let you know when they reply.").font(.ui(14)).foregroundStyle(Color.muted).frame(maxWidth: .infinity)
        case .connected: Text("Intro accepted.").font(.ui(15, "SemiBold")).foregroundStyle(Color.good).frame(maxWidth: .infinity)
        case .declined, .passed: Text("Passed. Kevin will use this for your next matches.").font(.ui(14)).foregroundStyle(Color.muted).frame(maxWidth: .infinity)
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
