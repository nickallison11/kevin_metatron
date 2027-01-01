import SwiftUI

/// The choices the website offers.
enum Options {
    static let stages = ["idea", "pre-seed", "seed", "series-a", "series-b", "series-c", "growth", "profitable"]
    static let sectors = ["Fintech", "SaaS", "Healthcare", "Climate", "AI", "Consumer", "Enterprise", "Developer tools", "Crypto", "Hardware", "Other"]
    static let regions = ["Global", "Africa", "Asia", "Europe", "Latin America", "Middle East", "North America", "Oceania"]
    /// Words other sources use for the same sector.
    private static let words = ["Fintech": ["fintech", "financial", "payments", "insurtech"], "SaaS": ["saas", "software"],
        "Healthcare": ["health", "healthcare", "healthtech", "medtech", "medical", "biotech"], "Climate": ["climate", "cleantech", "energy", "sustainability"],
        "AI": ["ai", "artificial intelligence", "machine learning"], "Developer tools": ["developer", "devtools"],
        "Crypto": ["crypto", "blockchain", "web3"], "Hardware": ["hardware", "robotics"]]
    /// "Blockchain / Web3" counts as Crypto; "retail" does not count as AI.
    static func sector(_ sector: String, covers text: String) -> Bool {
        let t = " " + text.lowercased().map { $0.isLetter || $0.isNumber ? $0 : " " } + " "
        return (words[sector] ?? [sector.lowercased()]).contains { t.contains(" " + $0 + " ") }
    }
    static func stage(_ stage: String, covers text: String) -> Bool {
        let key = { (s: String) in s.lowercased().filter { $0.isLetter || $0.isNumber } }
        return key(stage) == key(text)
    }
    private static let codes = "AF AL DZ AD AO AG AR AM AU AT AZ BS BH BD BB BE BZ BJ BT BO BA BW BR BN BG BF BI CV KH CM CA TD CL CN CO KM CG CR HR CY CZ DK DJ DM DO EC EG SV GQ EE SZ ET FJ FI FR GA GM GE DE GH GR GD GT GN GW GY HN HU IS IN ID IQ IE IL IT JM JP JO KZ KE KI KW KG LA LV LB LS LR LI LT LU MG MW MY MV MT MH MR MU MX FM MD MC MN ME MA MZ NA NR NP NL NZ NE NG MK NO OM PK PW PA PG PY PE PH PL PT QA RO RW KN LC VC WS SM ST SA SN RS SC SL SG SK SI SB ZA ES LK SR SE CH TW TJ TZ TH TL TG TO TT TN TR TM TV UG UA AE GB US UY UZ VU VN ZM"
    static let countries: [(code: String, name: String)] = Set(codes.split(separator: " ").map(String.init)).map { ($0, $0.placeName) }.sorted { $0.1 < $1.1 }
}

/// $250k, $1.5M.
func money(_ n: Int) -> String {
    if n >= 1_000_000 { return n % 1_000_000 == 0 ? "$\(n / 1_000_000)M" : "$\((Double(n) / 1_000_000).oneDecimal)M" }
    return n >= 1000 ? "$\(n / 1000)k" : "$\(n)"
}
func chequeSize(_ min: Int?, _ max: Int?) -> String? {
    switch (min, max) {
    case (let a?, let b?): a == b ? money(a) : "\(money(a)) – \(money(b))"
    case (let a?, nil): "From \(money(a))"
    case (nil, let b?): "Up to \(money(b))"
    default: nil
    }
}

/// A sheet that edits one part of the profile. It stays open, with what was
/// typed, until the save worked.
struct EditSheet<Content: View>: View {
    @Environment(\.dismiss) private var dismiss
    let title: String
    var action = "Save"
    var ready = true
    /// Off when another step follows in the same sheet.
    var last = true
    let save: () async throws -> Void
    @ViewBuilder var content: Content
    @State private var busy = false
    @State private var problem: String?
    var body: some View {
        NavigationStack {
            Page {
                if let problem { Text(problem).font(.ui(14)).foregroundStyle(Color.danger) }
                content
            }
            .disabled(busy)
            .navigationTitle(title).navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.disabled(busy) }
                ToolbarItem(placement: .confirmationAction) {
                    if busy { ProgressView() } else { Button(action, action: run).disabled(!ready) }
                }
            }
        }
        .interactiveDismissDisabled()
    }
    private func run() {
        busy = true; problem = nil
        Task {
            do { try await save(); if last { dismiss() } }
            catch { problem = error.localizedDescription }
            busy = false
        }
    }
}

struct Labeled<Content: View>: View {
    let label: String
    @ViewBuilder var content: Content
    var body: some View {
        VStack(alignment: .leading, spacing: 8) { Text(label).font(.ui(14, "Medium")); content }
    }
}

struct Field: View {
    enum Kind { case text, web, email }
    let label: String
    @Binding var text: String
    var hint = ""
    var kind = Kind.text
    init(_ label: String, text: Binding<String>, hint: String = "", kind: Kind = .text) { self.label = label; _text = text; self.hint = hint; self.kind = kind }
    var body: some View {
        Labeled(label: label) {
            TextField(hint, text: $text)
                .keyboardType(kind == .web ? .URL : kind == .email ? .emailAddress : .default)
                .textInputAutocapitalization(kind == .text ? .sentences : .never).autocorrectionDisabled(kind != .text)
                .accessibilityLabel(label).modifier(FieldBox())
        }
    }
}

struct LongField: View {
    let label: String
    @Binding var text: String
    var height: CGFloat = 150
    init(_ label: String, text: Binding<String>, height: CGFloat = 150) { self.label = label; _text = text; self.height = height }
    var body: some View {
        Labeled(label: label) {
            TextEditor(text: $text).font(.ui(16)).scrollContentBackground(.hidden).frame(minHeight: height).padding(10)
                .background(Color.card, in: .rect(cornerRadius: 12)).overlay(RoundedRectangle(cornerRadius: 12).stroke(Color.line))
                .accessibilityLabel(label)
        }
    }
}

/// Regions to switch on and off, and countries to add.
struct PlacesField: View {
    let label: String
    @Binding var chosen: [String]
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Choices(label: label, options: Options.regions, chosen: $chosen)
            Menu {
                ForEach(Options.countries, id: \.code) { c in Button(c.name) { if !chosen.contains(c.name) { chosen.append(c.name) } } }
            } label: { Text("Add a country") }.buttonStyle(Pill(primary: false))
        }
    }
}

/// Countries to add, and to tap away again. Keeps codes.
struct CountriesField: View {
    let label: String
    @Binding var codes: [String]
    var body: some View {
        Labeled(label: label) {
            VStack(alignment: .leading, spacing: 10) {
                if !codes.isEmpty {
                    Flow(gap: 8) {
                        ForEach(codes, id: \.self) { c in
                            Button { codes.removeAll { $0 == c } } label: { FilterPill(text: c.placeName, on: true) }
                                .buttonStyle(.plain).accessibilityAddTraits(.isSelected)
                        }
                    }
                }
                Menu {
                    ForEach(Options.countries, id: \.code) { c in Button(c.name) { if !codes.contains(c.code) { codes.append(c.code) } } }
                } label: { Text("Add a country") }.buttonStyle(Pill(primary: false))
            }
        }
    }
}

/// Whole US dollars.
struct MoneyField: View {
    let label: String
    @Binding var amount: Int?
    var body: some View {
        Labeled(label: label) {
            HStack(spacing: 4) {
                Text("$").foregroundStyle(Color.muted)
                TextField("", value: $amount, format: .number.locale(.english)).keyboardType(.numberPad).accessibilityLabel(label)
            }.modifier(FieldBox())
        }
    }
}

struct CountryField: View {
    let label: String
    @Binding var code: String
    var body: some View {
        Labeled(label: label) {
            Picker(label, selection: $code) {
                Text("Choose").tag("")
                // A place typed on another screen stays selectable.
                if !code.isEmpty, !Options.countries.contains(where: { $0.code == code }) { Text(code.placeName).tag(code) }
                ForEach(Options.countries, id: \.code) { Text($0.name).tag($0.code) }
            }
            .labelsHidden().padding(.leading, -12).frame(maxWidth: .infinity, alignment: .leading).modifier(FieldBox())
        }
    }
}

/// Chips to switch on and off.
struct Choices: View {
    let label: String
    let options: [String]
    @Binding var chosen: [String]
    var one = false
    /// "fintech" and "Fintech" are one choice.
    private func same(_ a: String, _ b: String) -> Bool { a.caseInsensitiveCompare(b) == .orderedSame }
    var body: some View {
        Labeled(label: label) {
            // Older choices that aren't in today's list can still be removed.
            Flow(gap: 8) {
                ForEach(options + chosen.filter { c in !options.contains { same($0, c) } }, id: \.self) { o in
                    let on = chosen.contains { same($0, o) }
                    Button {
                        if on { chosen.removeAll { same($0, o) } } else if one { chosen = [o] } else { chosen.append(o) }
                    } label: { FilterPill(text: o.stageName, on: on) }
                    .buttonStyle(.plain).accessibilityAddTraits(on ? .isSelected : [])
                }
            }
        }
    }
}

struct FilterPill: View {
    let text: String
    let on: Bool
    var body: some View {
        Text(text).font(.ui(14, "Medium")).lineLimit(1).foregroundStyle(on ? .white : Color.ink).padding(.horizontal, 14).frame(minHeight: 40)
            .background(on ? Color.brand : .tint, in: .capsule).contentShape(.capsule)
    }
}

struct TeamEditor: View {
    @Binding var team: [TeamDraft]
    var body: some View {
        ForEach($team) { $m in
            Card {
                Field("Full name", text: $m.name)
                Field("Role", text: $m.role)
                Field("LinkedIn", text: $m.linkedin, hint: "linkedin.com/in/…", kind: .web)
                Button("Remove", role: .destructive) { team.removeAll { $0.id == m.id } }.foregroundStyle(Color.danger).frame(minHeight: 44)
            }
        }
        if team.count < 20 { Button("Add a person") { team.append(TeamDraft()) }.buttonStyle(Pill(primary: false, wide: true)) }
    }
}
struct TeamDraft: Identifiable {
    let id = UUID()
    var name = "", role = "", linkedin = ""
    init() {}
    init(_ m: Member) { name = m.name ?? ""; role = m.role ?? ""; linkedin = m.linkedin ?? "" }
    var member: Member? { name.trimmed.nonEmpty.map { Member(name: $0, role: role.trimmed, linkedin: linkedin.trimmed) } }
}
extension String { var trimmed: String { trimmingCharacters(in: .whitespacesAndNewlines) } }

struct TeamRows: View {
    let team: [Member]
    var body: some View {
        ForEach(Array(team.enumerated()), id: \.offset) { _, m in
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text(m.name ?? "").font(.ui(15, "Medium"))
                    if let r = m.role.filled { Text(r).font(.ui(13)).foregroundStyle(Color.muted) }
                }
                Spacer()
                if let u = m.linkedin.filled?.webURL { Link("LinkedIn", destination: u).font(.ui(14, "Medium")).frame(minHeight: 44) }
            }
        }
    }
}

/// A label and its value; nothing when there's no value.
struct Fact: View {
    let label: String
    let value: String?
    init(_ label: String, _ value: String?) { self.label = label; self.value = value }
    var body: some View {
        if let value = value.filled {
            HStack(alignment: .firstTextBaseline) {
                Text(label).foregroundStyle(Color.muted); Spacer()
                Text(value).font(.ui(15, "Medium")).multilineTextAlignment(.trailing)
            }
        }
    }
}

/// Loading, or what went wrong with a way to try again.
struct Waiting: View {
    let problem: String?
    let retry: () async -> Void
    var body: some View {
        if let problem {
            VStack(spacing: 14) {
                Text(problem).foregroundStyle(Color.muted).multilineTextAlignment(.center)
                Button("Try again") { Task { await retry() } }.buttonStyle(Pill(primary: false))
            }.frame(maxWidth: .infinity).padding(.top, 140)
        } else { Loader().padding(.top, 160) }
    }
}
