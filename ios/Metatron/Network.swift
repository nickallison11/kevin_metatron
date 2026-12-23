import SwiftUI

struct NetworkView: View {
    @Environment(Store.self) private var store
    @State private var query = ""
    @State private var opened: Contact?
    @State private var adding = false
    private var list: [Contact] { store.contacts[store.role]!.filter { query.isEmpty || "\($0.name) \($0.firm) \($0.sector) \($0.place)".localizedCaseInsensitiveContains(query) } }
    var body: some View {
        NavigationStack {
            Page {
                HStack {
                    Text(store.role == .founder ? "My investors" : "My founders").font(.serif(34)); Spacer()
                    Menu {
                        Button("Add one person", systemImage: "person.badge.plus") { adding = true }
                        Button("Upload spreadsheet", systemImage: "tablecells") {}
                        Button("Export to Excel", systemImage: "square.and.arrow.up") {}
                    } label: { Image(systemName: "plus").font(.title3).frame(width: 44, height: 44) }.accessibilityLabel("Add")
                }
                HStack { Image(systemName: "magnifyingglass").foregroundStyle(Color.muted); TextField("Search contacts", text: $query) }.modifier(FieldBox())
                Card {
                    if list.isEmpty { Text("No contacts match.").foregroundStyle(Color.muted) }
                    ForEach(list) { c in
                        Button { opened = c } label: {
                            HStack(spacing: 12) {
                                Tile(name: c.name, size: 40)
                                VStack(alignment: .leading, spacing: 2) { Text(c.name).font(.ui(16, "SemiBold")); Text(c.firm).font(.ui(13)).foregroundStyle(Color.muted) }
                                Spacer()
                                if let s = c.status { Chip(s, color: s == "Connected" ? .good : .muted) } else if c.onMetatron { Chip("On metatron", color: .brandText) }
                            }.contentShape(.rect)
                        }.buttonStyle(.plain)
                    }
                }
            }
            .topBar(sample: true)
            .sheet(item: $opened) { ContactSheet(contact: $0).environment(store) }
            .sheet(isPresented: $adding) { AddContact().environment(store).presentationDetents([.medium]) }
        }
    }
}

struct ContactSheet: View {
    @Environment(Store.self) private var store
    @Environment(\.dismiss) private var dismiss
    let contact: Contact
    @State private var writing = false
    @State private var text = ""
    var body: some View {
        NavigationStack {
            Page {
                HStack(spacing: 14) {
                    Tile(name: contact.name, size: 56)
                    VStack(alignment: .leading) { Text(contact.name).font(.serif(28)); Text(contact.firm).foregroundStyle(Color.muted) }
                }
                Flow { Chip(contact.sector); Chip(contact.place); if let s = contact.status { Chip(s, color: .good) } }
                if writing {
                    Text("Message to \(contact.name)").font(.ui(14, "Medium"))
                    TextEditor(text: $text).font(.ui(16)).scrollContentBackground(.hidden).frame(minHeight: 190).padding(10)
                        .background(Color.card, in: .rect(cornerRadius: 12)).overlay(RoundedRectangle(cornerRadius: 12).stroke(Color.line))
                    Button("Send") {
                        if let i = store.contacts[store.role]!.firstIndex(where: { $0.id == contact.id }) { store.contacts[store.role]![i].status = "Waiting" }
                        dismiss()
                    }.buttonStyle(Pill(wide: true))
                    Text("One message per person. 3 left this week.").font(.ui(13)).foregroundStyle(Color.muted)
                } else if contact.status == nil {
                    Button("Ask Kevin to introduce you") {
                        text = "Hi \(contact.name.split(separator: " ")[0]),\n\nI'm Kevin, and I work with \(store.role == .founder ? "Thandi at Kariba Pay, who is raising a seed round" : "Amara at Tidewell Partners, who invests at seed").\n\nWould you be open to a short call?"
                        writing = true
                    }.buttonStyle(Pill(wide: true))
                }
            }
            .toolbar { ToolbarItem(placement: .topBarTrailing) { Button { dismiss() } label: { Image(systemName: "xmark") }.accessibilityLabel("Close") } }
        }
    }
}

struct AddContact: View {
    @Environment(Store.self) private var store
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var firm = ""
    var body: some View {
        Page {
            Text(store.role == .founder ? "Add an investor" : "Add a founder").font(.serif(30)).padding(.top, 16)
            TextField("Name", text: $name).modifier(FieldBox())
            TextField("Firm or company", text: $firm).modifier(FieldBox())
            Button("Add contact") { store.contacts[store.role]!.insert(Contact(name: name, firm: firm, sector: "Not checked", place: "–"), at: 0); dismiss() }
                .buttonStyle(Pill(wide: true)).disabled(name.isEmpty).opacity(name.isEmpty ? 0.5 : 1)
        }
    }
}
