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
    let at: Date?
    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            list("Checked by Kevin", "checkmark", .brandText, checked, note: at?.formatted(.dateTime.day().month().year().locale(.english)))
            list(saysLabel, "bubble.left", .muted, says)
        }
    }
    @ViewBuilder private func list(_ title: String, _ icon: String, _ color: Color, _ lines: [Checks.Line], note: String? = nil) -> some View {
        if !lines.isEmpty {
            VStack(alignment: .leading, spacing: 9) {
                HStack(alignment: .firstTextBaseline) {
                    Text(title).font(.ui(15, "SemiBold")); Spacer()
                    if let note { Text(note).font(.ui(13)).foregroundStyle(Color.muted) }
                }
                ForEach(Array(lines.enumerated()), id: \.offset) { _, l in
                    HStack(alignment: .firstTextBaseline, spacing: 10) {
                        Image(systemName: icon).font(.system(size: 12, weight: .semibold)).foregroundStyle(color).frame(width: 16).accessibilityHidden(true)
                        Text(line(l)).foregroundStyle(Color.ink).tint(.muted).fixedSize(horizontal: false, vertical: true)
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
