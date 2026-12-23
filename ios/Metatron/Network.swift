import SwiftUI

/// Someone the user added themself (GET /connector-profile/network).
struct Contact: Codable, Identifiable, Equatable {
    var id: UUID
    var role, name: String
    var email, firmOrCompany, linkedinUrl, website, sectorFocus, stageFocus, ticketSize, geography, oneLiner, notes: String?
    var typeCheck, typeReason: String?
    var typeConfirmed: Bool

    /// Listed as the right type, as far as anyone knows.
    var fits: Bool { typeConfirmed || typeCheck == nil || typeCheck == role || typeCheck == "both" }
    var typeNote: String? {
        if typeConfirmed { return nil }
        switch typeCheck {
        case nil: return "Not checked"
        case role, "both": return nil
        case "founder": return "Looks like a founder"
        case "investor": return "Looks like an investor"
        case "neither": return role == "investor" ? "Not an investor" : "Not a founder"
        default: return "Not sure"
        }
    }
    func matches(_ q: String) -> Bool {
        let all = [name, email, firmOrCompany, sectorFocus, stageFocus, geography, geography?.placeName, oneLiner, notes].compactMap { $0 }
        return q.split(separator: " ").allSatisfy { w in all.contains { $0.localizedCaseInsensitiveContains(w) } }
    }
}

struct NetworkLimits: Decodable { let contacts, contactLimit, enrichmentsLeft: Int }

/// Messages Kevin sent, or will send, to contacts (GET /reach-out).
struct ReachOuts: Decodable {
    struct Sent: Decodable { let contactId: UUID?; let status: String }
    let sent: [Sent]
    let used, limit: Int
    static func label(_ status: String) -> (text: String, color: Color) {
        switch status {
        case "scheduled": ("Goes out Monday", .brandText)
        case "connected": ("Connected", .good)
        case "passed": ("Passed", .muted)
        case "no_reply": ("No reply", .muted)
        default: ("Waiting", .star)
        }
    }
}

@MainActor @Observable final class Network {
    private let book: Book
    private(set) var contacts: [Contact] = []
    private(set) var limits: NetworkLimits?
    private(set) var reach: ReachOuts?
    private(set) var checking: Set<UUID> = []
    private(set) var loaded = false
    private(set) var problem: String?
    init(_ book: Book) { self.book = book }

    /// The people this user keeps: founders keep investors, investors keep founders.
    var kind: String { book.role == .founder ? "investor" : "founder" }

    func load() async {
        problem = nil
        do {
            contacts = try await book.request { try await API.shared.get("/connector-profile/network") }
            loaded = true
        } catch is CancellationError {} catch { problem = error.localizedDescription }
        await loadCounts()
    }
    private func loadCounts() async {
        if let l: NetworkLimits = try? await book.request({ try await API.shared.get("/connector-profile/network/limits") }) { limits = l }
        if let r: ReachOuts = try? await book.request({ try await API.shared.get("/reach-out") }) { reach = r }
    }
    func contact(_ id: UUID) -> Contact? { contacts.first { $0.id == id } }
    func status(_ id: UUID) -> String? { reach?.sent.first { $0.contactId == id }?.status }
    private func keep(_ c: Contact) { if let i = contacts.firstIndex(where: { $0.id == c.id }) { contacts[i] = c } else { contacts.insert(c, at: 0) } }

    struct Draft: Encodable, Sendable {
        var role = "", name = "", email = "", firmOrCompany = "", linkedinUrl = "", website = "", sectorFocus = "", stageFocus = "", ticketSize = "", geography = "", oneLiner = "", notes = ""
        /// Empty boxes are saved as nothing.
        var body: [String: String] {
            ["role": role, "name": name, "email": email, "firm_or_company": firmOrCompany, "linkedin_url": linkedinUrl, "website": website, "sector_focus": sectorFocus,
             "stage_focus": stageFocus, "ticket_size": ticketSize, "geography": geography, "one_liner": oneLiner, "notes": notes].compactMapValues(\.trimmed.nonEmpty)
        }
        init() {}
        init(_ c: Contact) {
            role = c.role; name = c.name; email = c.email ?? ""; firmOrCompany = c.firmOrCompany ?? ""; linkedinUrl = c.linkedinUrl ?? ""; website = c.website ?? ""
            sectorFocus = c.sectorFocus ?? ""; stageFocus = c.stageFocus ?? ""; ticketSize = c.ticketSize ?? ""; geography = c.geography ?? ""; oneLiner = c.oneLiner ?? ""; notes = c.notes ?? ""
        }
    }
    func add(_ d: Draft) async throws {
        var d = d
        d.role = kind
        let c: Contact = try await book.request { [d] in try await API.shared.post("/connector-profile/network", d.body) }
        keep(c)
        // Kevin looks them up on his own, like on the website.
        Task {
            if (limits?.enrichmentsLeft ?? 0) > 0 { try? await check(c.id) }
            await loadCounts()
        }
    }
    func update(_ id: UUID, _ d: Draft) async throws {
        keep(try await book.request { try await API.shared.put("/connector-profile/network/\(id.path)", d.body) })
    }
    func setEmail(_ id: UUID, _ email: String) async throws {
        guard let c = contact(id) else { return }
        var d = Draft(c)
        d.email = email
        try await update(id, d)
    }
    func remove(_ id: UUID, archive: Bool) async throws {
        try await book.request { try await API.shared.run(archive ? "POST" : "DELETE", "/connector-profile/network/\(id.path)\(archive ? "/archive" : "")") }
        contacts.removeAll { $0.id == id }
        await loadCounts()
    }
    func check(_ id: UUID) async throws {
        guard checking.insert(id).inserted else { return }
        defer { checking.remove(id) }
        keep(try await book.request { try await API.shared.post("/connector-profile/network/\(id.path)/check") })
        await loadCounts()
    }
    func confirmType(_ id: UUID) async throws {
        keep(try await book.request { try await API.shared.post("/connector-profile/network/\(id.path)/confirm-type") })
    }

    /// The message Kevin would send, or why he can't yet.
    struct Letter: Decodable {
        struct Block: Decodable { let code, text: String }
        let message, goesOut: String?
        let hasDeck: Bool?
        let block: Block?
    }
    func draft(_ id: UUID) async throws -> Letter { try await book.request { try await API.shared.post("/reach-out/\(id.path)/draft") } }
    private struct Send: Encodable, Sendable { let message: String; let shareDeck, confirmed: Bool }
    func send(_ id: UUID, _ message: String, deck: Bool, confirmed: Bool) async throws {
        try await book.request { try await API.shared.run("POST", "/reach-out/\(id.path)/send", Send(message: message, shareDeck: deck, confirmed: confirmed)) }
        await loadCounts()
        Task { await book.load() }
    }
}

struct NetworkView: View {
    @Environment(Book.self) private var book
    @State private var network: Network?
    var body: some View {
        NavigationStack {
            Group { if let network { ContactList(network: network) } else { Color.bg } }.topBar()
        }
        .task {
            if network == nil { network = Network(book) }
            await network?.load()
        }
    }
}

struct ContactList: View {
    let network: Network
    @State private var query = ""
    @State private var opened: Opened?
    @State private var adding = false
    private struct Opened: Identifiable { let id: UUID }
    private var investors: Bool { network.kind == "investor" }
    var body: some View {
        let list = network.contacts.filter { query.trimmed.isEmpty || $0.matches(query) }
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 14) {
                HStack {
                    Text(investors ? "My investors" : "My founders").font(.serif(34)); Spacer()
                    Button { adding = true } label: { Image(systemName: "plus").font(.title3).frame(width: 44, height: 44) }.accessibilityLabel(investors ? "Add an investor" : "Add a founder")
                }
                if !network.loaded { Waiting(problem: network.problem, retry: network.load) } else {
                    if let p = network.problem { Text(p).font(.ui(14)).foregroundStyle(Color.danger) }
                    if let l = network.limits { Text("\(l.contacts.formatted(.number.locale(.english))) of \(l.contactLimit.formatted(.number.locale(.english))) contacts · \(l.enrichmentsLeft) check\(l.enrichmentsLeft == 1 ? "" : "s") left this month").font(.ui(13)).foregroundStyle(Color.muted) }
                    if network.contacts.isEmpty {
                        Card {
                            Text(investors ? "Add investors you know, and Kevin can write to them for you." : "Add founders you know, and Kevin can write to them for you.").foregroundStyle(Color.muted)
                            Button(investors ? "Add an investor" : "Add a founder") { adding = true }.buttonStyle(Pill())
                        }
                    } else {
                        HStack { Image(systemName: "magnifyingglass").foregroundStyle(Color.muted); TextField("Search contacts", text: $query).autocorrectionDisabled() }.modifier(FieldBox())
                        if list.isEmpty { Text("No contacts match.").foregroundStyle(Color.muted) }
                        ForEach(list) { c in
                            Button { opened = Opened(id: c.id) } label: { row(c) }.buttonStyle(.plain)
                            Divider().overlay(Color.line)
                        }
                    }
                }
            }.padding(.horizontal, 18).padding(.top, 8).padding(.bottom, 28)
        }
        .background(Color.bg).foregroundStyle(Color.ink).font(.ui(15)).scrollDismissesKeyboard(.interactively)
        .refreshable { await network.load() }
        .sheet(item: $opened) { ContactSheet(network: network, id: $0.id) }
        .sheet(isPresented: $adding) { ContactEditor(network: network, contact: nil) }
    }
    private func row(_ c: Contact) -> some View {
        HStack(spacing: 12) {
            Tile(name: c.name, size: 40)
            VStack(alignment: .leading, spacing: 2) {
                Text(c.name).font(.ui(16, "SemiBold")).lineLimit(1)
                if let f = c.firmOrCompany.filled ?? c.oneLiner.filled { Text(f).font(.ui(13)).foregroundStyle(Color.muted).lineLimit(1) }
            }
            Spacer(minLength: 8)
            if network.checking.contains(c.id) { Chip("Checking…") }
            else if let s = network.status(c.id).map(ReachOuts.label) { Chip(s.text, color: s.color).fixedSize() }
            else if let t = c.typeNote { Chip(t, color: c.fits ? .muted : .star).fixedSize() }
        }.contentShape(.rect).accessibilityElement(children: .combine)
    }
}

struct ContactSheet: View {
    @Environment(\.dismiss) private var dismiss
    let network: Network
    let id: UUID
    @State private var editing = false
    @State private var deleting = false
    @State private var writing = false
    @State private var busy = false
    @State private var problem: String?
    var body: some View {
        NavigationStack {
            Page {
                if let c = network.contact(id) { content(c) }
            }
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Menu {
                        Button("Edit", systemImage: "pencil") { editing = true }
                        Button("Archive", systemImage: "archivebox") { act { try await network.remove(id, archive: true); dismiss() } }
                        Button("Delete", systemImage: "trash", role: .destructive) { deleting = true }
                    } label: { Image(systemName: "ellipsis") }.accessibilityLabel("Contact options")
                }
                ToolbarItem(placement: .topBarTrailing) { Button { dismiss() } label: { Image(systemName: "xmark") }.accessibilityLabel("Close") }
            }
            .navigationDestination(isPresented: $writing) { ReachOutView(network: network, id: id) { dismiss() } }
        }
        .sheet(isPresented: $editing) { ContactEditor(network: network, contact: network.contact(id)) }
        .confirmationDialog("Delete this contact?", isPresented: $deleting, titleVisibility: .visible) {
            Button("Delete", role: .destructive) { act { try await network.remove(id, archive: false); dismiss() } }
        } message: { Text("This can't be undone.") }
    }

    @ViewBuilder private func content(_ c: Contact) -> some View {
        PageHeader(name: c.name, logo: nil, meta: [c.firmOrCompany])
        let status = network.status(id)
        if status != nil || c.typeNote != nil {
            Flow {
                if let s = status.map(ReachOuts.label) { Chip(s.text, color: s.color) }
                if let t = c.typeNote { Chip(t, color: c.fits ? .muted : .star) }
            }
        }
        if let o = c.oneLiner.filled { Text(o).font(.ui(16)).fixedSize(horizontal: false, vertical: true) }
        if status == nil {
            Button("Ask Kevin to reach out") { writing = true }.buttonStyle(Pill(wide: true))
        } else if status == "waiting" || status == "scheduled" { Text("Kevin will tell you when they answer.").foregroundStyle(Color.muted) }
        if !c.fits {
            if let r = c.typeReason.filled { Text(r).font(.ui(14)).foregroundStyle(Color.muted) }
            Button(c.role == "investor" ? "Is an investor" : "Is a founder") { act { try await network.confirmType(id) } }.buttonStyle(Pill(primary: false, wide: true)).disabled(busy)
        } else if c.typeCheck == nil, !c.typeConfirmed {
            Button { act { try await network.check(id) } } label: { if network.checking.contains(id) { Text("Kevin is checking…") } else { Text("Ask Kevin to check them") } }
                .buttonStyle(Pill(primary: false, wide: true)).disabled(busy || network.checking.contains(id))
        }
        if let problem { Text(problem).font(.ui(14)).foregroundStyle(Color.danger) }
        let facts = [("Email", c.email), ("Sector", c.sectorFocus), ("Stage", c.stageFocus), ("Cheque size", c.ticketSize), ("Based in", c.geography.filled?.placeName)].filter { $0.1.filled != nil }
        if !facts.isEmpty { Card { ForEach(facts, id: \.0) { Fact($0.0, $0.1) } } }
        if let n = c.notes.filled { Card { Eyebrow("Notes"); Text(n).fixedSize(horizontal: false, vertical: true) } }
        let links = [("Website", c.website), ("LinkedIn", c.linkedinUrl)].compactMap { l, u in u.filled?.webURL.map { (l, $0) } }
        if !links.isEmpty { HStack { ForEach(links, id: \.0) { Link($0.0, destination: $0.1).buttonStyle(Pill(primary: false)) } } }
    }

    private func act(_ work: @escaping () async throws -> Void) {
        busy = true; problem = nil
        Task { do { try await work() } catch { problem = error.localizedDescription }; busy = false }
    }
}

struct ContactEditor: View {
    let network: Network
    let contact: Contact?
    @State private var d = Network.Draft()
    private var investor: Bool { (contact?.role ?? network.kind) == "investor" }
    var body: some View {
        EditSheet(title: contact != nil ? "Edit contact" : investor ? "Add an investor" : "Add a founder", action: contact == nil ? "Add" : "Save",
                  ready: !d.name.trimmed.isEmpty && (d.email.trimmed.isEmpty || d.email.contains("@"))) {
            if let contact { try await network.update(contact.id, d) } else { try await network.add(d) }
        } content: {
            Field("Name", text: $d.name)
            Field("Email", text: $d.email, kind: .email)
            Field(investor ? "Firm" : "Company", text: $d.firmOrCompany)
            Field("LinkedIn", text: $d.linkedinUrl, hint: "linkedin.com/in/…", kind: .web)
            if contact != nil {
                Field("Website", text: $d.website, hint: "example.com", kind: .web)
                Field("Sector", text: $d.sectorFocus)
                Field("Stage", text: $d.stageFocus)
                if investor { Field("Cheque size", text: $d.ticketSize) }
                Field("Based in", text: $d.geography)
                LongField("What they do", text: $d.oneLiner, height: 80)
            }
            LongField("Notes", text: $d.notes, height: 90)
        }
        .onAppear { if let contact { d = Network.Draft(contact) } }
    }
}

/// Kevin's message to a contact: written for the user, who changes and sends it.
struct ReachOutView: View {
    @Environment(Store.self) private var store
    let network: Network
    let id: UUID
    let close: () -> Void
    @State private var letter: Network.Letter?
    @State private var text = ""
    @State private var email = ""
    @State private var deck = true
    @State private var allowed = false
    @State private var busy = false
    @State private var sent = false
    @State private var problem: String?

    var body: some View {
        Page {
            let name = network.contact(id)?.name ?? "them"
            if sent {
                VStack(spacing: 14) {
                    Image(systemName: "checkmark").font(.title2.weight(.semibold)).foregroundStyle(Color.good)
                    Text(letter?.goesOut.filled.map { "Goes out \($0)" } ?? "Sent").font(.serif(28)).multilineTextAlignment(.center)
                    Text("Kevin will tell you when they answer.").foregroundStyle(Color.muted)
                    Button("Done", action: close).buttonStyle(Pill())
                }.frame(maxWidth: .infinity).padding(.top, 80)
            } else if let b = letter?.block { blocked(b) }
            else if letter?.message != nil {
                LongField("Message to \(name)", text: $text, height: 230)
                if text.count > 1500 { Text("Keep it under 1,500 characters.").font(.ui(14)).foregroundStyle(Color.danger) }
                if letter?.hasDeck == true { Toggle("Include my pitch deck", isOn: $deck).tint(.brand).padding(.trailing, 3) }
                Toggle("I'm allowed to contact this person", isOn: $allowed).tint(.brand).padding(.trailing, 3)
                if let problem { Text(problem).font(.ui(14)).foregroundStyle(Color.danger) }
                Button { send() } label: { if busy { ProgressView().tint(.white) } else { Text("Send") } }
                    .buttonStyle(Pill(wide: true)).disabled(busy || !ready)
                let left = network.reach.map { max(0, $0.limit - $0.used) }
                Text(["One message per person.", left.map { "\($0) left this week." }, letter?.goesOut.filled.map { "Goes out \($0)." }].compactMap { $0 }.joined(separator: " ")).font(.ui(13)).foregroundStyle(Color.muted)
            } else if let problem {
                Text(problem).foregroundStyle(Color.muted)
                Button("Try again") { Task { await write() } }.buttonStyle(Pill(primary: false))
            } else { Loader(label: "Kevin is writing").padding(.top, 140) }
        }
        .navigationBarTitleDisplayMode(.inline)
        .task { if letter == nil { await write() } }
    }
    private var ready: Bool { allowed && text.trimmed.count >= 20 && text.count <= 1500 }

    @ViewBuilder private func blocked(_ b: Network.Letter.Block) -> some View {
        let c = network.contact(id)
        Card {
            Text(b.text).fixedSize(horizontal: false, vertical: true)
            if b.code == "mismatch", let r = c?.typeReason.filled { Text(r).font(.ui(14)).foregroundStyle(Color.muted) }
            if let problem { Text(problem).font(.ui(14)).foregroundStyle(Color.danger) }
            switch b.code {
            case "mismatch": Button(c?.role == "founder" ? "Is a founder" : "Is an investor") { fix { try await network.confirmType(id) } }.buttonStyle(Pill()).disabled(busy)
            case "email", "bad_email":
                Field("Email", text: $email, hint: "name@example.com", kind: .email)
                Button("Save and continue") { fix { try await network.setEmail(id, email.trimmed) } }.buttonStyle(Pill()).disabled(busy || !email.contains("@"))
            case "profile": Button("Open profile") { store.tab = .profile; close() }.buttonStyle(Pill())
            case "check", "error": Button("Try again") { fix { if b.code == "check" { try await network.check(id) } } }.buttonStyle(Pill()).disabled(busy)
            default: EmptyView()
            }
        }
    }

    private func write() async {
        problem = nil; letter = nil
        do {
            var l = try await network.draft(id)
            // Kevin looks someone up before he writes to them.
            if l.block?.code == "check" {
                do { try await network.check(id); l = try await network.draft(id) } catch { problem = error.localizedDescription }
            }
            letter = l
            text = l.message ?? ""
        } catch is CancellationError {} catch { problem = error.localizedDescription }
    }
    private func fix(_ work: @escaping () async throws -> Void) {
        busy = true; problem = nil
        Task {
            do { try await work(); await write() } catch { problem = error.localizedDescription }
            busy = false
        }
    }
    private func send() {
        busy = true; problem = nil
        Task {
            do { try await network.send(id, text.trimmed, deck: deck && letter?.hasDeck == true, confirmed: allowed); sent = true }
            catch { problem = error.localizedDescription }
            busy = false
        }
    }
}
