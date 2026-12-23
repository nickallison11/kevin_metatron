import SwiftUI

struct BrowseView: View {
    @Environment(Store.self) private var store
    @State private var query = ""
    @State private var mine = false
    @State private var sector = "Sector"
    @State private var stage = "Stage"
    @State private var view = "Cards"
    private let views = ["Cards": "square.stack", "List": "list.bullet", "Feed": "text.bubble", "By fit": "chart.bar"]

    private var results: [Party] {
        store.others.filter { p in
            (!mine || p.fit != nil) && (sector == "Sector" || p.sector == sector) && (stage == "Stage" || p.stage == stage)
                && (query.isEmpty || "\(p.name) \(p.person) \(p.sector) \(p.place)".localizedCaseInsensitiveContains(query))
        }.sorted { ($0.fit ?? 0) > ($1.fit ?? 0) }
    }
    private func options(_ first: String, _ key: KeyPath<Party, String>) -> [String] { [first] + Set(store.others.map { $0[keyPath: key] }).sorted() }

    var body: some View {
        NavigationStack {
            Page {
                HStack {
                    Text(store.role == .founder ? "Browse investors" : "Browse startups").font(.serif(34))
                    Spacer()
                    Menu {
                        Picker("View", selection: $view) { ForEach(["Cards", "List", "Feed", "By fit"], id: \.self) { Label($0, systemImage: views[$0]!) } }
                    } label: { Image(systemName: views[view]!).frame(width: 44, height: 44) }.accessibilityLabel("View")
                }
                HStack {
                    Image(systemName: "magnifyingglass").foregroundStyle(Color.muted)
                    TextField("Search name, sector or country", text: $query)
                }.modifier(FieldBox())
                ScrollView(.horizontal) {
                    HStack(spacing: 8) {
                        Button { mine.toggle() } label: { filter("Your matches", on: mine) }
                        menu($stage, options("Stage", \.stage), on: stage != "Stage")
                        menu($sector, options("Sector", \.sector), on: sector != "Sector")
                    }
                }.scrollIndicators(.hidden)
                if results.isEmpty { Text("Nothing matches those filters.").foregroundStyle(Color.muted).padding(.top, 20) }
                content
            }
            .topBar(sample: true)
        }
    }

    @ViewBuilder private var content: some View {
        switch view {
        case "List": Card { ForEach(results) { row($0) } }
        case "Feed":
            ForEach(results.filter { $0.fit != nil }) { p in
                Card { row(p); (Text("Kevin · ").foregroundStyle(Color.brandText) + Text(p.why)).font(.ui(15)) }
            }
        case "By fit":
            group("Strong fit", results.filter { ($0.fit ?? 0) >= 80 }, .good)
            group("Worth a look", results.filter { (40..<80).contains($0.fit ?? 0) }, .star)
            group("Not matched yet", results.filter { $0.fit == nil }, .muted)
        default:
            ForEach(results) { p in
                link(p) {
                    Card {
                        HStack(spacing: 12) {
                            Tile(name: p.name)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(p.name).font(.ui(17, "SemiBold")); Text(p.place).font(.ui(13)).foregroundStyle(Color.muted)
                            }
                            Spacer()
                            if let f = p.fit { Chip("\(f)% fit", color: f >= 80 ? .good : .star) }
                        }
                        Text(p.blurb).multilineTextAlignment(.leading)
                        Flow { Chip(p.sector); Chip(p.stage); Chip(p.money); IntroChip(intro: p.intro) }
                    }
                }
            }
        }
    }
    @ViewBuilder private func group(_ title: String, _ rows: [Party], _ color: Color) -> some View {
        if !rows.isEmpty { Eyebrow(title, color: color); Card { ForEach(rows) { row($0) } } }
    }
    private func link<V: View>(_ p: Party, @ViewBuilder _ label: () -> V) -> some View {
        NavigationLink { DetailView(id: p.id) } label: { label() }.buttonStyle(.plain)
    }
    private func row(_ p: Party) -> some View {
        link(p) {
            HStack(spacing: 12) {
                Tile(name: p.name, size: 40)
                VStack(alignment: .leading, spacing: 2) {
                    Text(p.name).font(.ui(16, "SemiBold")); Text("\(p.sector) · \(p.stage)").font(.ui(13)).foregroundStyle(Color.muted)
                }
                Spacer()
                if let f = p.fit { Text("\(f)%").font(.mono(14)) }
                Image(systemName: "chevron.right").font(.system(size: 12, weight: .semibold)).foregroundStyle(Color.muted)
            }.contentShape(.rect)
        }
    }
    private func filter(_ t: String, on: Bool) -> some View {
        Text(t).font(.ui(14, "Medium")).foregroundStyle(on ? .white : Color.ink).padding(.horizontal, 14).frame(minHeight: 38)
            .background(on ? Color.brand : .tint, in: .capsule)
    }
    private func menu(_ value: Binding<String>, _ options: [String], on: Bool) -> some View {
        Menu { Picker("", selection: value) { ForEach(options, id: \.self) { Text($0 == options[0] ? "Any" : $0).tag($0) } } } label: { filter(value.wrappedValue + " ▾", on: on) }
    }
}

struct DetailView: View {
    @Environment(Store.self) private var store
    let id: String
    @State private var stars = 0
    @State private var reviewing = false
    private var founder: Bool { store.role == .founder }
    var body: some View {
        if let p = store.party(id) {
            Page {
                PartyHeader(party: p)
                if p.fit != nil {
                    Button(p.intro == .none ? "Introduce us" : "Open match") { store.opened = p }.buttonStyle(Pill(wide: true))
                }
                PartyFacts(party: p, founder: founder)
                if !founder {
                    Card { Text("Angel Score").font(.serif(23)); ScoreRow(label: "Team", value: 84); ScoreRow(label: "Market", value: 80); ScoreRow(label: "Traction", value: 86); ScoreRow(label: "Pitch", value: 75) }
                }
                Card {
                    HStack { Text("Reviews").font(.serif(23)); Spacer(); Label(p.stars.formatted(), systemImage: "star.fill").foregroundStyle(Color.star) }
                    Text(founder ? "“Fast answers and honest feedback, even on the no.”" : "“Clear problem, and the team ships fast.”").font(.serif(19, italic: true))
                    Text("Platform member · 2 weeks ago").font(.ui(13)).foregroundStyle(Color.muted)
                    if founder && p.intro != .connected {
                        Text("You can review this investor once you've connected with them.").font(.ui(14)).foregroundStyle(Color.muted)
                    } else {
                        Divider()
                        Text(stars == 0 ? "Your review" : "Thanks, saved.").font(.ui(15, "SemiBold"))
                        HStack { ForEach(1..<6) { i in Button { stars = i } label: { Image(systemName: i <= stars ? "star.fill" : "star").font(.title3).foregroundStyle(Color.star).frame(width: 44, height: 44) }.accessibilityLabel("\(i) stars") } }
                    }
                }
            }.navigationBarTitleDisplayMode(.inline)
        }
    }
}
