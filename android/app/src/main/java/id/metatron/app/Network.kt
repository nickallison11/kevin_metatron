package id.metatron.app

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role as Kind
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import java.util.Locale
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/** Someone the user added themself (GET /connector-profile/network). */
@Serializable
data class Contact(
    val id: String, val role: String, val name: String, val email: String? = null, val firmOrCompany: String? = null, val linkedinUrl: String? = null,
    val website: String? = null, val sectorFocus: String? = null, val stageFocus: String? = null, val ticketSize: String? = null, val geography: String? = null,
    val oneLiner: String? = null, val notes: String? = null, val typeCheck: String? = null, val typeReason: String? = null, val typeConfirmed: Boolean,
) {
    val investor get() = role == "investor"
    /** Listed as the right type, as far as anyone knows. */
    val fits get() = typeConfirmed || typeCheck == null || typeCheck == role || typeCheck == "both"
    val typeNote get() = if (typeConfirmed) null else when (typeCheck) {
        null -> "Not checked"
        role, "both" -> null
        "founder" -> "Looks like a founder"
        "investor" -> "Looks like an investor"
        "neither" -> if (investor) "Not an investor" else "Not a founder"
        else -> "Not sure"
    }
    fun matches(query: String) = query.foundIn(name, email, firmOrCompany, sectorFocus, stageFocus, geography, geography?.placeName, oneLiner, notes)
}

@Serializable data class NetworkLimits(val contacts: Int, val contactLimit: Int, val enrichmentsLeft: Int)

/** Messages Kevin sent, or will send, to contacts (GET /reach-out). */
@Serializable
data class ReachOuts(val sent: List<Sent>, val used: Int, val limit: Int) {
    @Serializable data class Sent(val contactId: String? = null, val status: String)
}

/** The message Kevin would send, or why he can't yet. */
@Serializable
data class Letter(val message: String? = null, val goesOut: String? = null, val hasDeck: Boolean? = null, val block: Block? = null) {
    @Serializable data class Block(val code: String, val text: String)
}

class Network(private val book: Book, private val scope: CoroutineScope) {
    var contacts by mutableStateOf<List<Contact>>(emptyList()); private set
    var limits by mutableStateOf<NetworkLimits?>(null); private set
    var reach by mutableStateOf<ReachOuts?>(null); private set
    var checking by mutableStateOf<Set<String>>(emptySet()); private set
    var loaded by mutableStateOf(false); private set
    var problem by mutableStateOf<String?>(null); private set

    /** The people this user keeps: founders keep investors, investors keep founders. */
    val investors get() = book.founder
    private val root = "/connector-profile/network"

    suspend fun load() {
        problem = null
        try { contacts = book.request { book.api.get(root) }; loaded = true } catch (e: ApiError) { problem = e.message }
        loadCounts()
    }
    private suspend fun loadCounts() {
        try { limits = book.request { book.api.get("$root/limits") } } catch (_: ApiError) {}
        try { reach = book.request { book.api.get("/reach-out") } } catch (_: ApiError) {}
    }

    fun contact(id: String?) = contacts.firstOrNull { it.id == id }
    fun status(id: String) = reach?.sent?.firstOrNull { it.contactId == id }?.status
    private fun keep(c: Contact) { contacts = if (contacts.any { it.id == c.id }) contacts.map { if (it.id == c.id) c else it } else listOf(c) + contacts }

    suspend fun add(fields: Map<String, String?>) {
        val c: Contact = book.request { book.api.ask("POST", root, body(fields + ("role" to if (investors) "investor" else "founder"))) }
        keep(c)
        // Kevin looks them up on his own, like on the website.
        scope.launch {
            if ((limits?.enrichmentsLeft ?: 0) > 0) try { check(c.id) } catch (_: ApiError) {}
            loadCounts()
        }
    }
    /** Changes these fields and keeps the others. */
    suspend fun update(c: Contact, fields: Map<String, String?>) {
        val now = mapOf(
            "role" to c.role, "name" to c.name, "email" to c.email, "firm_or_company" to c.firmOrCompany, "linkedin_url" to c.linkedinUrl, "website" to c.website, "sector_focus" to c.sectorFocus,
            "stage_focus" to c.stageFocus, "ticket_size" to c.ticketSize, "geography" to c.geography, "one_liner" to c.oneLiner, "notes" to c.notes,
        )
        keep(book.request { book.api.ask("PUT", "$root/${c.id}", body(now + fields)) })
    }
    /** Empty boxes are saved as nothing. */
    private fun body(fields: Map<String, String?>) = JsonObject(buildMap<String, JsonElement> { fields.forEach { (k, v) -> v.filled?.let { put(k, JsonPrimitive(it)) } } })

    suspend fun remove(id: String, archive: Boolean) {
        book.request { if (archive) book.api.run("$root/$id/archive") else book.api.send("DELETE", "$root/$id") }
        contacts = contacts.filter { it.id != id }
        loadCounts()
    }
    suspend fun check(id: String) {
        if (id in checking) return
        checking = checking + id
        try { keep(book.request { book.api.post("$root/$id/check") }) } finally { checking = checking - id }
        loadCounts()
    }
    suspend fun confirmType(id: String) = keep(book.request { book.api.post("$root/$id/confirm-type") })

    suspend fun draft(id: String): Letter = book.request { book.api.post("/reach-out/$id/draft") }
    suspend fun send(id: String, message: String, deck: Boolean, confirmed: Boolean) {
        book.request { book.api.send("POST", "/reach-out/$id/send", JsonObject(mapOf(
            "message" to JsonPrimitive(message), "share_deck" to JsonPrimitive(deck), "confirmed" to JsonPrimitive(confirmed),
        ))) }
        loadCounts()
        scope.launch { book.load() }
    }
}

private val someone = Regex(".+@.+")
private val Int.grouped get() = String.format(Locale.UK, "%,d", this)

@Composable
private fun StatusChip(status: String) = when (status) {
    "scheduled" -> Chip("Goes out Monday", palette.brandText)
    "connected" -> Chip("Connected", palette.good)
    "passed" -> Chip("Passed")
    "no_reply" -> Chip("No reply")
    else -> Chip("Waiting", palette.star)
}

@Composable
fun NetworkScreen(book: Book) {
    val network = book.network
    WhileShown(book) { network.load() }
    val query = rememberTextFieldState()
    val at = rememberLazyListState()
    val add = if (network.investors) "Add an investor" else "Add a founder"
    val typed = query.typed
    val list = remember(network.contacts, typed) { network.contacts.filter { typed.isEmpty() || it.matches(typed) } }
    TabFrame({ network.load() }) {
        LazyColumn(Modifier.fillMaxSize(), at, PaddingValues(start = 18.dp, end = 18.dp, top = 8.dp, bottom = 28.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
            item("title") {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(if (network.investors) "My investors" else "My founders", Modifier.weight(1f), style = serif(34))
                    IconTap(R.drawable.plus, add) { book.nav.open(Page.EditPerson(null)) }
                }
            }
            if (!network.loaded) { item("wait") { Waiting(network.problem, Modifier.fillMaxWidth().padding(top = 160.dp)) { network.load() } }; return@LazyColumn }
            network.problem?.let { item("problem") { Bad(it) } }
            network.limits?.let { l ->
                item("limits") { Muted("${l.contacts.grouped} of ${l.contactLimit.grouped} contacts · ${l.enrichmentsLeft} check${if (l.enrichmentsLeft == 1) "" else "s"} left this month", size = 13) }
            }
            if (network.contacts.isEmpty()) item("none") {
                Card {
                    Muted("Add ${if (network.investors) "investors" else "founders"} you know, and Kevin can write to them for you.", size = 15)
                    Pill(add) { book.nav.open(Page.EditPerson(null)) }
                }
            } else {
                item("search") { SearchBox(query, "Search contacts") }
                if (list.isEmpty()) item("nobody") { Muted("No contacts match.", size = 15) }
                items(list, { it.id }) { c -> Column { ContactRow(c, network) { book.nav.open(Page.Person(c.id)) }; HorizontalDivider(Modifier.padding(top = 11.dp), color = palette.line) } }
            }
        }
    }
}

@Composable
private fun ContactRow(c: Contact, network: Network, open: () -> Unit) =
    Row(Modifier.fillMaxWidth().clickable(role = Kind.Button, onClick = open).padding(vertical = 3.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Tile(c.name, null, 40.dp)
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Text(c.name, maxLines = 1, overflow = TextOverflow.Ellipsis, style = ui(16, 600))
            (c.firmOrCompany.filled ?: c.oneLiner.filled)?.let { Muted(it, size = 13, maxLines = 1) }
        }
        val status = network.status(c.id)
        val note = c.typeNote
        if (c.id in network.checking) Chip("Checking…") else if (status != null) StatusChip(status) else if (note != null) Chip(note, if (c.fits) palette.muted else palette.star)
    }

@Composable
fun PersonPage(id: String, book: Book) {
    val p = palette
    val here = LocalShown.current
    val web = LocalUriHandler.current
    val network = book.network
    val work = here.work
    val idle = work.busy == null
    var deleting by remember { mutableStateOf(false) }
    val c = network.contact(id)
    val back = { book.nav.close(here) }
    PageFrame(back = back, action = {
        if (c != null && idle) MoreMenu("Contact options",
            "Edit" to { book.nav.open(Page.EditPerson(id)) }, "Archive" to { work.run { network.remove(id, true); back() } }, "Delete" to { deleting = true }, danger = "Delete")
    }) {
        // Removed on another device.
        if (c == null) return@PageFrame Muted("This contact isn't in your list any more.", size = 15)
        PageHeader(c.name, null, listOf(c.firmOrCompany))
        val status = network.status(id)
        val note = c.typeNote
        if (status != null || note != null) Flow {
            if (status != null) StatusChip(status)
            if (note != null) Chip(note, if (c.fits) p.muted else p.star)
        }
        c.oneLiner.filled?.let { Text(it) }
        if (status == null) Pill("Ask Kevin to reach out", Modifier.fillMaxWidth()) { book.nav.open(Page.ReachOut(id)) }
        else if (status == "waiting" || status == "scheduled") Muted("Kevin will tell you when they answer.", size = 15)
        if (!c.fits) {
            c.typeReason.filled?.let { Muted(it) }
            Pill(if (c.investor) "Is an investor" else "Is a founder", Modifier.fillMaxWidth(), primary = false, busy = !idle) { work.run { network.confirmType(id) } }
        } else if (c.typeCheck == null && !c.typeConfirmed) {
            val checking = id in network.checking
            Pill(if (checking) "Kevin is checking…" else "Ask Kevin to check them", Modifier.fillMaxWidth(), primary = false, enabled = idle && !checking) { work.run { network.check(id) } }
        }
        work.problem?.let { Bad(it) }
        val facts = listOf("Email" to c.email, "Sector" to c.sectorFocus, "Stage" to c.stageFocus, "Cheque size" to c.ticketSize, "Based in" to c.geography.filled?.placeName).filter { it.second.filled != null }
        if (facts.isNotEmpty()) Card { facts.forEach { (l, v) -> Fact(l, v) } }
        c.notes.filled?.let { Card { Eyebrow("Notes"); Text(it, style = ui(15)) } }
        val links = listOf("Website" to c.website, "LinkedIn" to c.linkedinUrl).filter { it.second.filled != null }
        if (links.isNotEmpty()) Flow(8) { links.forEach { (l, u) -> Pill(l, primary = false) { web.openUri(u.orEmpty().trim().webUrl) } } }
    }
    if (deleting) Confirm("Delete this contact?", "This can't be undone.", "Delete", { deleting = false }) { work.run { network.remove(id, false); back() } }
}

@Composable
fun PersonEditor(id: String?, book: Book) {
    val network = book.network
    val c = remember { network.contact(id) }
    val investor = c?.investor ?: network.investors
    val name = rememberText(c?.name); val email = rememberText(c?.email); val firm = rememberText(c?.firmOrCompany); val linkedin = rememberText(c?.linkedinUrl)
    val site = rememberText(c?.website); val sector = rememberText(c?.sectorFocus); val stage = rememberText(c?.stageFocus); val cheque = rememberText(c?.ticketSize)
    val place = rememberText(c?.geography); val line = rememberText(c?.oneLiner); val notes = rememberText(c?.notes)
    val fields: Map<String, TextFieldState> = mapOf(
        "name" to name, "email" to email, "firm_or_company" to firm, "linkedin_url" to linkedin, "website" to site, "sector_focus" to sector,
        "stage_focus" to stage, "ticket_size" to cheque, "geography" to place, "one_liner" to line, "notes" to notes,
    )
    EditPage(
        book.nav, if (c != null) "Edit contact" else if (investor) "Add an investor" else "Add a founder", fields.mapValues { it.value.typed }, if (c == null) "Add" else "Save",
        ready = name.text.isNotBlank() && (email.text.isBlank() || someone.matches(email.typed)),
        save = { fields.mapValues { it.value.typed }.let { if (c != null) network.update(c, it) else network.add(it) } },
    ) {
        Field("Name", name)
        Field("Email", email, input = Input.Email)
        Field(if (investor) "Firm" else "Company", firm)
        Field("LinkedIn", linkedin, "linkedin.com/in/…", Input.Web)
        if (c != null) {
            Field("Website", site, "example.com", Input.Web)
            Field("Sector", sector)
            Field("Stage", stage)
            if (investor) Field("Cheque size", cheque)
            Field("Based in", place)
            LongField("What they do", line, 3)
        }
        LongField("Notes", notes, 3)
    }
}

/** Kevin's message to a contact: written for the user, who changes and sends it. */
@Composable
fun ReachOutPage(id: String, book: Book) {
    val here = LocalShown.current
    val network = book.network
    val work = here.work
    val text = rememberTextFieldState()
    val email = rememberTextFieldState()
    var deck by rememberSaveable { mutableStateOf(true) }
    var allowed by rememberSaveable { mutableStateOf(false) }
    var sent by rememberSaveable { mutableStateOf(false) }
    var filled by rememberSaveable { mutableStateOf<String?>(null) }
    var leaving by remember { mutableStateOf(false) }
    val letter = here.data as? Letter
    val name = network.contact(id)?.name ?: "them"

    suspend fun write() {
        here.data = null
        var l = network.draft(id)
        // Kevin looks someone up before he writes to them.
        if (l.block?.code == "check") try { network.check(id); l = network.draft(id) } catch (e: ApiError) { here.data = l; throw e }
        here.data = l
    }
    fun fix(work0: suspend () -> Unit) = work.run("fix") { work0(); write() }
    LaunchedEffect(Unit) { if (letter == null) work.run("write") { write() } }
    // A new message replaces the box; coming back to the same one keeps the changes.
    LaunchedEffect(letter) {
        val m = letter?.message
        if (m != null && m != filled) { text.edit { replace(0, length, m) }; filled = m }
    }

    PageFrame(back = {
        if (work.busy == "send") return@PageFrame
        if (!sent && filled != null && text.typed != filled?.trim()) leaving = true else book.nav.close(here)
    }) {
        val block = letter?.block
        val problem = work.problem
        if (sent) Column(Modifier.fillMaxWidth().padding(top = 80.dp), Arrangement.spacedBy(14.dp), Alignment.CenterHorizontally) {
            Icon(painterResource(R.drawable.check), null, Modifier.size(32.dp), palette.good)
            Text(letter?.goesOut.filled?.let { "Goes out $it" } ?: "Sent", textAlign = TextAlign.Center, style = serif(28))
            Muted("Kevin will tell you when they answer.", size = 15)
            Pill("Done") { book.nav.close(here) }
        }
        else if (block != null) Blocked(block, id, book, work, email, ::fix)
        else if (letter?.message != null) {
            LongField("Message to $name", text, 9)
            if (text.text.length > 1500) Bad("Keep it under 1,500 characters.")
            if (letter.hasDeck == true) SwitchRow("Include my pitch deck", deck) { deck = it }
            SwitchRow("I'm allowed to contact this person", allowed) { allowed = it }
            problem?.let { Bad(it) }
            Pill("Send", Modifier.fillMaxWidth(), enabled = allowed && text.typed.length >= 20 && text.text.length <= 1500, busy = work.busy == "send") {
                val message = text.typed
                work.run("send") { network.send(id, message, deck && letter.hasDeck == true, allowed); sent = true }
            }
            val left = network.reach?.let { (it.limit - it.used).coerceAtLeast(0) }
            Muted(listOfNotNull("One message per person.", left?.let { "$it left this week." }, letter.goesOut.filled?.let { "Goes out $it." }).joinToString(" "), size = 13)
        } else if (problem != null && work.busy == null) Problem(problem, Modifier.padding(top = 100.dp)) { work.run("write") { write() } }
        else Box(Modifier.fillMaxWidth().padding(top = 180.dp), Alignment.Center) { Loader("Kevin is writing") }
    }
    if (leaving) Confirm("Leave without sending?", null, "Leave", { leaving = false }) { book.nav.close(here) }
}

@Composable
private fun Blocked(b: Letter.Block, id: String, book: Book, work: Work, email: TextFieldState, fix: (suspend () -> Unit) -> Unit) = Card {
    val network = book.network
    val c = network.contact(id)
    val busy = work.busy != null
    Text(b.text, style = ui(15))
    if (b.code == "mismatch") c?.typeReason.filled?.let { Muted(it) }
    work.problem?.let { Bad(it) }
    when (b.code) {
        "mismatch" -> Pill(if (c?.investor == false) "Is a founder" else "Is an investor", busy = busy) { fix { network.confirmType(id) } }
        "email", "bad_email" -> {
            Field("Email", email, "name@example.com", Input.Email)
            Pill("Save and continue", enabled = someone.matches(email.typed), busy = busy) { val to = email.typed; fix { if (c != null) network.update(c, mapOf("email" to to)) } }
        }
        "profile" -> Pill("Open profile") { book.nav.profile() }
        "check", "error" -> Pill("Try again", busy = busy) { fix { if (b.code == "check") network.check(id) } }
    }
}
