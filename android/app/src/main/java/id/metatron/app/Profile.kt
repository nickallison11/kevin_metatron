package id.metatron.app

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.net.Uri
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.SnapshotStateList
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role as Kind
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import java.io.ByteArrayOutputStream
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.RequestBody
import okhttp3.RequestBody.Companion.toRequestBody

@Composable
fun ProfileScreen(me: Me, book: Book) {
    WhileShown(book) { book.loadIfOld() }
    val at = rememberScrollState()
    TabFrame({ book.load() }) {
        if (book.loaded) Column(
            Modifier.fillMaxSize().verticalScroll(at).padding(horizontal = 18.dp).padding(top = 8.dp, bottom = 28.dp), Arrangement.spacedBy(16.dp),
        ) {
            book.problem?.let { Bad(it) }
            if (book.founder) FounderProfile(book) else InvestorProfileView(me, book)
        } else Waiting(book.problem) { book.load() }
    }
}

/** Logo, name and the line under it. Tapping the logo changes it. */
@Composable
private fun Header(book: Book, name: String?, line: String?, website: String?, edit: () -> Unit) {
    val p = palette
    val context = LocalContext.current
    val work = book.logoWork
    val pick = rememberLauncherForActivityResult(PickVisualMedia()) { uri ->
        if (uri != null) work.run { book.uploadLogo(context.applicationContext.logo(uri)) }
    }
    val choose = { pick.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly)) }
    var menu by remember { mutableStateOf(false) }
    Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
        Box(Modifier.clip(RoundedCornerShape(16.dp)).clickable(work.busy == null, role = Kind.Button) { menu = true }.padding(bottom = 6.dp).semantics(mergeDescendants = true) { contentDescription = "Change logo" }) {
            Tile(name ?: "?", book.logo?.logoUrl, 64.dp)
            if (work.busy != null) Box(Modifier.size(64.dp).background(p.bg.copy(alpha = 0.7f)), Alignment.Center) { Spinner() }
            Box(Modifier.align(Alignment.BottomEnd).offset(y = 5.dp).size(22.dp).background(p.brand, CircleShape), Alignment.Center) {
                Icon(painterResource(R.drawable.edit), null, Modifier.size(13.dp), Color.White)
            }
            Menu(menu, { menu = false }, listOfNotNull(
                "Choose a photo" to { choose() },
                if (website.filled != null) "Use the one on your website" to { work.run { book.logoFromWebsite() } } else null,
            ).toTypedArray())
        }
        Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) {
            Text(name ?: "Add your name", style = serif(30))
            line.filled?.let { Muted(it, size = 15) }
        }
        Quiet("Edit", onClick = edit)
    }
    work.problem?.let { Bad(it) }
}

/** The photo as a PNG small enough for the server (2 MB), with see-through parts kept. */
private suspend fun Context.logo(uri: Uri): RequestBody = withContext(Dispatchers.IO) {
    fun shrunk(side: Int): Bitmap? = if (Build.VERSION.SDK_INT >= 28) ImageDecoder.decodeBitmap(ImageDecoder.createSource(contentResolver, uri)) { d, info, _ ->
        val k = minOf(1.0, side.toDouble() / maxOf(info.size.width, info.size.height))
        d.setTargetSize((info.size.width * k).toInt().coerceAtLeast(1), (info.size.height * k).toInt().coerceAtLeast(1))
        d.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
    } else {
        val o = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        contentResolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, o) }
        o.inJustDecodeBounds = false
        // Rounded up to the next power of two, so it is never larger than asked.
        val times = maxOf(o.outWidth, o.outHeight) / side
        o.inSampleSize = if (times < 1) 1 else times.takeHighestOneBit() * 2
        contentResolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, o) }
    }
    val bytes = try {
        listOf(800, 400).firstNotNullOfOrNull { side ->
            val out = ByteArrayOutputStream()
            shrunk(side)?.compress(Bitmap.CompressFormat.PNG, 100, out)
            out.toByteArray().takeIf { it.size in 1..<2_000_000 }
        }
    } catch (_: IOException) { null } catch (_: SecurityException) { null }
    (bytes ?: throw ApiError(400, "Couldn't open that photo. Try another one.")).toRequestBody("image/png".toMediaType())
}

/** A card with a title and an Edit button. */
@Composable
private fun PartCard(title: String, edit: () -> Unit, content: @Composable ColumnScope.() -> Unit) = Card {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(title, Modifier.weight(1f), style = serif(23))
        Quiet("Edit", Modifier.semantics { contentDescription = "Edit $title" }, onClick = edit)
    }
    content()
}

// Founder

@Composable
private fun FounderProfile(book: Book) {
    val s = book.startup
    fun edit(part: Part) = book.nav.open(Page.Edit(part))
    Header(book, s?.companyName.filled, s?.oneLiner, s?.website) { edit(Part.Company) }
    book.deckRequests.forEach { key(it.id) { DeckRequestCard(it, book) } }
    DeckCard(book)
    book.extras?.let { if (it.angelScore != null || it.missing.isNotEmpty()) LinksCard(it) { id -> edit(Part.Link(id)) } }
    PartCard("Company", { edit(Part.Company) }) {
        Fact("Legal name", s?.legalName)
        Fact("Stage", s?.stage.filled?.stageName)
        Fact("Sector", s?.sector)
        Fact("Country", s?.country.filled?.placeName)
        Fact("Website", s?.website)
        if (listOf(s?.stage, s?.sector, s?.country, s?.website).all { it.filled == null }) Muted("Stage, sector, country and website.", size = 15)
    }
    Column(Modifier.padding(top = 6.dp), Arrangement.spacedBy(6.dp)) {
        Text("Pitch", style = serif(27))
        Muted("${Pitch.sections.size - book.missing.size} of ${Pitch.sections.size} sections ready")
    }
    Pitch.sections.forEach { section ->
        val open = { edit(Part.PitchSection(section.key)) }
        val pitch = book.pitch
        val team = pitch?.team.orEmpty()
        val filled = section.texts.mapNotNull { t -> pitch?.let(t.get).filled?.let { t to it } }
        PartCard(section.label, open) {
            if (section.key == "team") TeamRows(team)
            filled.forEach { (t, text) ->
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    if (section.texts.size > 1 || section.key == "team") Text(t.label, color = palette.muted, style = ui(13, 500))
                    Text(if (t.key == "incorporation_country") text.placeName else text, style = ui(15))
                }
            }
            if (filled.isEmpty() && (section.key != "team" || team.isEmpty())) Quiet("Add ${if (section.key == "team") "your team" else section.label.lowercase()}", onClick = open)
            // What's still open in a section that has something in it.
            else section.texts.filter { t -> filled.none { it.first === t } }.forEach { t ->
                Column {
                    Text(t.label, color = palette.muted, style = ui(13, 500))
                    Quiet("Add", onClick = open)
                }
            }
        }
    }
}

/** The founder's links that count towards the Angel Score. */
private class ExtraLink(val label: String, val hint: String)
private val extraLinks = linkedMapOf(
    "name" to ExtraLink("Your name", ""), "linkedin" to ExtraLink("Your LinkedIn", "linkedin.com/in/…"),
    "company_linkedin" to ExtraLink("Company LinkedIn", "linkedin.com/company/…"), "x" to ExtraLink("X", "x.com/…"), "github" to ExtraLink("GitHub", "github.com/…"),
)

@Composable
private fun LinksCard(e: FounderExtras, edit: (String) -> Unit) = Card {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text("Angel Score", Modifier.weight(1f), style = serif(23)); Text(e.angelScore?.toString() ?: "–", style = serif(36))
    }
    val missing = e.missing.filter { it.id in extraLinks }
    if (missing.isNotEmpty()) Flow(8) { missing.forEach { m -> FilterPill("${extraLinks[m.id]?.label} +${m.points}", false) { edit(m.id) } } }
    extraLinks.forEach { (id, link) ->
        val value = e.value(id) ?: return@forEach
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Muted(link.label, size = 15)
            Text(value.removePrefix("https://").removePrefix("www."), Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.MiddleEllipsis, textAlign = androidx.compose.ui.text.style.TextAlign.End, style = ui(15))
            Quiet("Edit", Modifier.semantics { contentDescription = "Edit ${link.label}" }) { edit(id) }
        }
    }
}

// Investor

@Composable
private fun InvestorProfileView(me: Me, book: Book) {
    val p = book.investor
    fun edit(part: Part) = book.nav.open(Page.Edit(part))
    var reviews by remember { mutableStateOf<InvestorDetail?>(null) }
    LaunchedEffect(Unit) { reviews = try { book.request { book.api.get("/investor-profile/public/${me.id}") } } catch (_: ApiError) { null } }

    Header(book, p?.firmName.filled ?: me.name, me.name.takeIf { "@" !in it && p?.firmName.filled != null }, p?.website) { edit(Part.Firm) }
    PartCard("Thesis", { edit(Part.Thesis) }) { TextOr(p?.investmentThesis, "Add your thesis so Kevin can match you.") }
    PartCard("What you invest in", { edit(Part.Focus) }) {
        if (p?.stages.isNullOrEmpty() && p?.sectors.isNullOrEmpty() && p?.geographies.isNullOrEmpty() && p?.ticketSizeMin == null && p?.ticketSizeMax == null) Muted("Add your stages, sectors, regions and cheque size.", size = 15)
        Fact("Stages", p?.stages.orEmpty().joinToString { it.stageName })
        Fact("Sectors", p?.sectors.orEmpty().joinToString { it.sectorName })
        Fact("Where you invest", p?.geographies.orEmpty().joinToString())
        Fact("Cheque size", chequeSize(p?.ticketSizeMin, p?.ticketSizeMax))
        Fact("Based in", p?.countries.orEmpty().joinToString { it.placeName })
    }
    PartCard("About you", { edit(Part.About) }) { TextOr(p?.bio, "Add a few lines about you.") }
    PartCard("Investment team", { edit(Part.FirmTeam) }) {
        val team = p?.teamMembers.orEmpty().filter { it.name.filled != null }
        if (team.isEmpty()) Muted("Add the people founders will meet.", size = 15) else TeamRows(team)
    }
    PartCard("Firm details", { edit(Part.Firm) }) {
        Fact("Website", p?.website)
        Fact("LinkedIn", p?.linkedinUrl)
        Fact("Accredited", if (p?.isAccredited == true) "Yes" else "No")
    }
    if (me.paid) PartCard("Pass message", { edit(Part.PassMessage) }) {
        Muted("Sent when you decline.")
        p?.passMessageTemplate.filled?.let { Text(it, style = ui(15)) }
    }
    p?.investorScore?.let { InvestorScoreCard(it) }
    reviews?.let { r -> ReviewsCard("What founders say about you", r.summary.avgStars, r.summary.reviewCount, r.reviews.map { it.line }) }
}

@Composable
private fun TextOr(text: String?, empty: String) { val t = text.filled; if (t != null) Text(t, style = ui(15)) else Muted(empty, size = 15) }

@Composable
private fun InvestorScoreCard(score: InvestorScore) = Card {
    val p = palette
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text("Investor Score", Modifier.weight(1f), style = serif(23)); Text("${score.score}", style = serif(36)); Muted(" /100", size = 15)
    }
    score.parts.orEmpty().forEach { part ->
        Row(Modifier.semantics(mergeDescendants = true) {}, Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
            Box(Modifier.size(20.dp).background(if (part.done) p.good.copy(alpha = 0.18f) else p.tint, CircleShape), Alignment.Center) {
                if (part.done) Icon(painterResource(R.drawable.check), "Done", Modifier.size(12.dp), p.good)
            }
            Text(part.label, Modifier.weight(1f), style = ui(15))
            Text(if (part.done) "${part.points}" else "+${part.points}", color = p.muted, style = mono(13))
        }
    }
}

// Editing one part

@Composable
fun PartEditor(part: Part, me: Me, book: Book) = when (part) {
    Part.Company -> CompanyEditor(me, book)
    is Part.PitchSection -> PitchEditor(part.key, book)
    is Part.Link -> LinkEditor(part.id, book)
    Part.Focus -> FocusEditor(book)
    Part.Firm -> FirmEditor(me, book)
    Part.FirmTeam -> {
        val team = rememberTeam(book.investor?.teamMembers)
        EditPage(book.nav, "Investment team", team.toList(), save = { book.save(mapOf("team_members" to team.json)) }) { TeamEditor(team) }
    }
    Part.Thesis -> TextEditor(book, "Thesis", "What do you invest in, and why?", "investment_thesis", book.investor?.investmentThesis, 9)
    Part.About -> TextEditor(book, "About you", "About you", "bio", book.investor?.bio, 7)
    Part.PassMessage -> TextEditor(book, "Pass message", "Sent when you decline", "pass_message_template", book.investor?.passMessageTemplate, 8, "{company} and {firm} are filled in for you.")
}

private fun value(s: String?): JsonElement = s.filled?.let(::JsonPrimitive) ?: JsonNull
private fun value(list: List<String>): JsonElement = JsonArray(list.map(::JsonPrimitive))

/** Kept with the page, so turning the phone doesn't lose it. */
@Composable
private fun rememberTeam(saved: List<Member>?): SnapshotStateList<PersonDraft> {
    val here = LocalShown.current
    @Suppress("UNCHECKED_CAST")
    return remember {
        here.data as? SnapshotStateList<PersonDraft> ?: mutableStateListOf<PersonDraft>().also {
            it += saved.orEmpty().map(::PersonDraft).ifEmpty { listOf(PersonDraft()) }; here.data = it
        }
    }
}
private val List<PersonDraft>.json get() = JsonArray(mapNotNull { it.member }.map { jsonOf("name" to it.name, "role" to it.role, "linkedin" to it.linkedin) })

@Composable
private fun TextEditor(book: Book, title: String, label: String, key: String, saved: String?, lines: Int, note: String? = null) {
    val text = rememberText(saved)
    EditPage(book.nav, title, text.typed, save = { book.save(mapOf(key to value(text.typed))) }) {
        LongField(label, text, lines)
        if (note != null) Muted(note)
    }
}

@Composable
private fun CompanyEditor(me: Me, book: Book) {
    val s = book.startup
    val name = rememberText(s?.companyName); val line = rememberText(s?.oneLiner); val site = rememberText(s?.website)
    val sector = rememberText(s?.sector); val legal = rememberText(s?.legalName)
    var stage by rememberSaveable { mutableStateOf(s?.stage.filled) }
    var country by rememberSaveable { mutableStateOf(s?.country.orEmpty()) }
    EditPage(book.nav, "Company", listOf(name.typed, line.typed, site.typed, sector.typed, legal.typed, stage, country), ready = name.text.isNotBlank(), save = {
        val website = site.typed
        book.save(mapOf(
            "company_name" to value(name.typed), "legal_name" to value(legal.typed), "one_liner" to value(line.typed), "stage" to value(stage),
            "sector" to value(sector.typed), "country" to value(country), "website" to value(website),
        ))
        if (website.isNotEmpty()) book.logoSoon()
    }) {
        Field("Company name", name)
        Field("One line about it", line)
        Field("Website", site, "example.com", Input.Web)
        WebsiteFill<StartupProfile>(me, book, site.typed, { book.fromWebsite(it) }) { f ->
            f.companyName.filled?.let(name::setTextAndPlaceCursorAtEnd); f.oneLiner.filled?.let(line::setTextAndPlaceCursorAtEnd); f.sector.filled?.let(sector::setTextAndPlaceCursorAtEnd)
            f.stage.filled?.let { stage = it }; f.country.filled?.let { country = it }
        }
        Choices("Stage", Options.stages, listOfNotNull(stage), one = true) { stage = it.firstOrNull() }
        Field("Sector", sector, "Fintech, Payments")
        CountryField("Country", country) { country = it }
        Field("Legal name", legal)
    }
}

/** Kevin reads the website and fills the form; nothing is saved until Save. */
@Composable
private fun <T> WebsiteFill(me: Me, book: Book, site: String, read: suspend (String) -> T, use: (T) -> Unit) {
    if (!me.paid) return
    val scope = rememberCoroutineScope()
    var busy by remember { mutableStateOf(false) }
    var note by remember { mutableStateOf<String?>(null) }
    Pill("Fill from website", Modifier.fillMaxWidth(), primary = false, enabled = site.isNotEmpty(), busy = busy) {
        busy = true; note = null
        scope.launch {
            note = try { use(read(site)); "Filled in from your website. Check it, then save." } catch (e: ApiError) { e.message }
            busy = false
        }
    }
    note?.let { Muted(it) }
}

@Composable
private fun PitchEditor(key: String, book: Book) {
    val section = Pitch.sections.first { it.key == key }
    val saved = section.texts.map { t -> book.pitch?.let(t.get).orEmpty() }
    val texts = saved.map { rememberText(it) }
    val team = if (key == "team") rememberTeam(book.pitch?.teamMembers) else null
    // The server keeps the old text when a field is sent empty.
    val emptied = saved.zip(texts).any { (old, new) -> old.isNotBlank() && new.text.isBlank() }
    EditPage(book.nav, section.label, texts.map { it.typed } to team?.toList(), ready = !emptied && (team != null || texts.any { it.text.isNotBlank() }), save = {
        val changed = section.texts.indices.filter { texts[it].typed != saved[it].trim() }.associate { section.texts[it].key to JsonPrimitive(texts[it].typed) }
        book.savePitch(if (team == null) changed else changed + ("team_members" to team.json))
    }) {
        team?.let { TeamEditor(it) }
        section.texts.forEachIndexed { i, t -> if (t.short) Field(t.label, texts[i]) else LongField(t.label, texts[i]) }
        if (emptied) Muted("This can be changed, but not left empty.")
    }
}

@Composable
private fun LinkEditor(id: String, book: Book) {
    val link = extraLinks.getValue(id)
    val saved = book.extras?.value(id).orEmpty()
    val text = rememberText(saved)
    EditPage(book.nav, link.label, text.typed, ready = text.typed != saved, save = { book.saveLink(id, text.typed) }) {
        Field(link.label, text, link.hint, if (id == "name") Input.Text else Input.Web)
    }
}

@Composable
private fun FocusEditor(book: Book) {
    val p = book.investor
    var stages by rememberSaveable { mutableStateOf(p?.stages.orEmpty()) }
    var sectors by rememberSaveable { mutableStateOf(p?.sectors.orEmpty()) }
    var places by rememberSaveable { mutableStateOf(p?.geographies.orEmpty()) }
    var based by rememberSaveable { mutableStateOf(p?.countries.orEmpty()) }
    val from = rememberText(p?.ticketSizeMin?.toString()); val to = rememberText(p?.ticketSizeMax?.toString())
    val min = from.typed.toLongOrNull(); val max = to.typed.toLongOrNull()
    val fine = min == null || max == null || min <= max
    EditPage(book.nav, "What you invest in", listOf(stages, sectors, places, based, min, max), ready = fine, save = {
        book.save(mapOf(
            "stages" to value(stages), "sectors" to value(sectors), "geographies" to value(places), "countries" to value(based), "country" to value(based.firstOrNull()), "ticket_size_min" to JsonPrimitive(min), "ticket_size_max" to JsonPrimitive(max),
        ))
    }) {
        Choices("Stages", Options.stages, stages) { stages = it }
        Choices("Sectors", Options.sectors, sectors) { sectors = it }
        PlacesField("Where do you invest?", places) { places = it }
        MoneyField("Cheque from (USD)", from)
        MoneyField("Cheque up to (USD)", to)
        if (!fine) Bad("The first amount should be the smaller one.")
        CountriesField("Based in", based) { based = it }
    }
}

@Composable
private fun FirmEditor(me: Me, book: Book) {
    val p = book.investor
    val name = rememberText(p?.firmName); val site = rememberText(p?.website); val linkedin = rememberText(p?.linkedinUrl)
    var accredited by rememberSaveable { mutableStateOf(p?.isAccredited ?: false) }
    var found by remember { mutableStateOf<InvestorProfile?>(null) }
    EditPage(book.nav, "Firm details", listOf(name.typed, site.typed, linkedin.typed, accredited, found), save = {
        val f = found
        book.save(buildMap {
            put("firm_name", value(name.typed)); put("website", value(site.typed)); put("linkedin_url", value(linkedin.typed)); put("is_accredited", JsonPrimitive(accredited))
            f?.investmentThesis.filled?.let { put("investment_thesis", value(it)) }; f?.bio.filled?.let { put("bio", value(it)) }; f?.country.filled?.let { c -> val all = (p?.countries.orEmpty() + c).distinct(); put("countries", value(all)); put("country", value(all.first())) }
            f?.stages?.let { put("stages", value(it)) }; f?.sectors?.let { put("sectors", value(it)) }
            f?.ticketSizeMin?.let { put("ticket_size_min", JsonPrimitive(it)) }; f?.ticketSizeMax?.let { put("ticket_size_max", JsonPrimitive(it)) }
        })
    }) {
        Field("Firm name", name)
        Field("Website", site, "example.com", Input.Web)
        WebsiteFill<InvestorProfile>(me, book, site.typed, { book.fromWebsite(it) }) { f -> f.firmName.filled?.let(name::setTextAndPlaceCursorAtEnd); found = f }
        found?.let { f ->
            Card(fill = palette.feature) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("ALSO SAVED FROM YOUR WEBSITE", Modifier.weight(1f), palette.steel, style = eyebrow); Quiet("Leave out") { found = null }
                }
                f.investmentThesis.filled?.let { Text(it, style = ui(15)) }
                f.bio.filled?.let { Text(it, style = ui(15)) }
                Fact("Stages", f.stages.orEmpty().joinToString { it.stageName }); Fact("Sectors", f.sectors.orEmpty().joinToString())
                Fact("Cheque size", chequeSize(f.ticketSizeMin, f.ticketSizeMax)); Fact("Based in", f.country.filled?.placeName)
            }
        }
        Field("Your LinkedIn", linkedin, "linkedin.com/in/…", Input.Web)
        SwitchRow("Accredited investor", accredited) { accredited = it }
    }
}
