import SwiftUI

// MARK: - What the server sends

/// Which of the investor's own criteria a startup meets.
struct Criteria: Decodable, Equatable {
    struct Item: Decodable, Equatable { let key, state, text: String }
    let met, total: Int
    /// "Meets 3 of your 4 criteria", and "3 of 4" where space is short.
    let text, short: String
    let items: [Item]
    var color: Color { met == total ? .good : .muted }
}

/// What Kevin confirmed about a company, and what is only their word.
struct Checks: Decodable {
    struct Line: Decodable { let text: String; let source, url: String? }
    let checked, says: [Line]
    let saysLabel: String
    let notFound: [String]
    let checkedAt: Date?
}

/// The user's own checks (GET /company-checks/me).
struct OwnChecks: Decodable {
    let checked, claims: [Checks.Line]
    let notFound: [String]
    /// What to fix, when the website couldn't be checked.
    let note: String?
    let pending: Bool
    let checkedAt: Date?
}

// MARK: - The criteria

struct CriteriaBox: View {
    let criteria: Criteria
    var body: some View {
        Card(fill: .feature) {
            Text(criteria.text).font(.serif(23)).fixedSize(horizontal: false, vertical: true)
            Flow(gap: 8) {
                ForEach(criteria.items, id: \.key) { i in
                    let yes = i.state == "yes"
                    HStack(spacing: 6) {
                        Image(systemName: yes ? "checkmark" : "minus").font(.system(size: 11, weight: .semibold))
                        Text(i.text).font(.ui(14, "Medium")).fixedSize(horizontal: false, vertical: true)
                    }
                    .foregroundStyle(yes ? Color.brandText : .muted)
                    .padding(.horizontal, 12).padding(.vertical, 7)
                    .background((yes ? Color.brandText : .muted).opacity(0.13), in: .rect(cornerRadius: 17))
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel("\(i.text), \(yes ? "met" : i.state == "no" ? "not met" : "not known")")
                }
            }
        }
    }
}

// MARK: - The checks

struct CheckLists: View {
    let checked: [Checks.Line]
    let says: [Checks.Line]
    let saysLabel: String
    let notFound: [String]
    let at: Date?
    /// On the company's own profile, under its own title.
    var own = false
    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            list(own ? "Confirmed" : "Checked by Kevin", "checkmark", .brandText, checked, note: at?.formatted(.dateTime.day().month().year().locale(.english)))
            list(saysLabel, "bubble.left", .muted, says)
            list(own ? "Not on your website" : "Not on their website", "minus", .muted, notFound.map { Checks.Line(text: $0, source: nil, url: nil) }, text: .muted)
        }
    }
    @ViewBuilder private func list(_ title: String, _ icon: String, _ color: Color, _ lines: [Checks.Line], note: String? = nil, text: Color = .ink) -> some View {
        if !lines.isEmpty {
            VStack(alignment: .leading, spacing: 9) {
                HStack(alignment: .firstTextBaseline) {
                    Text(title).font(.ui(15, "SemiBold")); Spacer()
                    if let note { Text(note).font(.ui(13)).foregroundStyle(Color.muted) }
                }
                ForEach(Array(lines.enumerated()), id: \.offset) { _, l in
                    HStack(alignment: .firstTextBaseline, spacing: 10) {
                        Image(systemName: icon).font(.system(size: 12, weight: .semibold)).foregroundStyle(color).frame(width: 16).accessibilityHidden(true)
                        Text(line(l)).foregroundStyle(text).tint(.muted).fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
        }
    }
    /// "Backed Sky.Garden · Website", where the source opens the page.
    private func line(_ l: Checks.Line) -> AttributedString {
        var all = AttributedString(l.text)
        guard let source = l.source.filled else { return all }
        var dot = AttributedString(" · "), from = AttributedString(source)
        dot.foregroundColor = .muted; from.foregroundColor = .muted
        if let u = l.url.filled.flatMap({ URL(string: $0) }) { from.link = u; from.underlineStyle = .single }
        all.append(dot); all.append(from)
        return all
    }
}

/// What Kevin confirmed about the user, as their matches see it, so a mistake
/// can be fixed first.
struct OwnChecksCard: View {
    @Environment(Book.self) private var book
    /// The saved website: a new one is checked again.
    let website: String?
    let seenBy: String
    @State private var own: OwnChecks?
    @State private var busy = false
    @State private var problem: String?
    var body: some View {
        Card {
            VStack(alignment: .leading, spacing: 2) {
                Text("Checked by Kevin").font(.serif(23))
                Text("\(seenBy) see this").font(.ui(14)).foregroundStyle(Color.muted)
            }
            if let own, !busy {
                if let n = own.note { Text(n).foregroundStyle(Color.muted) }
                CheckLists(checked: own.checked, says: own.claims, saysLabel: "Your website says", notFound: own.notFound, at: own.checkedAt, own: true)
                if website.filled != nil, !own.pending { Button("Check again") { Task { await again() } }.buttonStyle(Pill(primary: false)) }
            } else if busy || problem == nil { Loader() }
            if let problem { Text(problem).font(.ui(14)).foregroundStyle(Color.danger) }
        }
        .task(id: website) {
            await load()
            // A first check takes a few seconds: look again until it is done.
            while !Task.isCancelled, own?.pending == true {
                try? await Task.sleep(for: .seconds(6))
                await load()
            }
        }
    }
    private func load() async {
        do { own = try await book.request { try await API.shared.get("/company-checks/me") }; problem = nil }
        catch { if own == nil, !Task.isCancelled { problem = error.localizedDescription } }
    }
    private func again() async {
        busy = true; problem = nil
        do { own = try await book.request { try await API.shared.post("/company-checks/me", [String: String]()) } }
        catch { problem = error.localizedDescription }
        busy = false
    }
}
