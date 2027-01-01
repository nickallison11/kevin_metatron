@file:UseSerializers(Dates::class)

package id.metatron.app

import android.content.SharedPreferences
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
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
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role as Kind
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import java.time.Instant
import kotlin.math.roundToInt
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.serialization.Serializable
import kotlinx.serialization.UseSerializers
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

// What the server sends

/** A startup in the directory (GET /ratings/startups). */
@Serializable
data class StartupRow(
    val userId: String, val companyName: String? = null, val oneLiner: String? = null, val stage: String? = null, val sector: String? = null,
    val country: String? = null, val pitchDeckUrl: String? = null, val logoUrl: String? = null, val angelScore: Int? = null,
    val communityScore: Double? = null, val ratingCount: Int, val verified: Boolean,
)

/** An investor in the directory (GET /investor-profile/all). */
@Serializable
data class InvestorRow(
    val userId: String, val firmName: String? = null, val bio: String? = null, val country: String? = null, val logoUrl: String? = null,
    val countries: List<String>? = null, val sectors: List<String>? = null, val stages: List<String>? = null, val ticketSizeMin: Long? = null, val ticketSizeMax: Long? = null,
    val investorScore: InvestorScore? = null, val verified: Boolean,
)
@Serializable data class RatingRow(val investorUserId: String, val reviewCount: Int, val avgStars: Double? = null)

@Serializable
data class StartupDetail(val profile: Profile, val angelScore: AngelScore? = null, val angelRating: AngelRating? = null, val communityScore: CommunityScore? = null, val reviews: List<Entry>) {
    @Serializable
    data class Profile(
        val companyName: String? = null, val oneLiner: String? = null, val stage: String? = null, val sector: String? = null, val country: String? = null,
        val website: String? = null, val companyLinkedinUrl: String? = null, val companyXUrl: String? = null, val companyGithubUrl: String? = null,
        val pitchDeckUrl: String? = null, val logoUrl: String? = null, val deckPublic: Boolean? = null,
    )
    @Serializable
    data class Entry(
        val id: String, val label: String, val overallStars: Int, val teamScore: Int? = null, val marketScore: Int? = null, val tractionScore: Int? = null,
        val productScore: Int? = null, val comment: String? = null, val createdAt: Instant,
    ) { val line get() = ReviewLine(id, overallStars, label, comment, createdAt) }
}
@Serializable data class MyStartupReview(val review: StartupDetail.Entry? = null, val namedLabel: String, val hiddenLabel: String)

@Serializable
data class InvestorDetail(
    val profile: Profile, val summary: Summary, val reviews: List<Entry>, val canReview: Boolean, val investorScore: InvestorScore? = null,
    val linkedin: LinkedIn? = null, val namedLabel: String? = null, val hiddenLabel: String? = null,
) {
    @Serializable
    data class Profile(
        val firmName: String? = null, val bio: String? = null, val investmentThesis: String? = null, val country: String? = null, val website: String? = null,
        val logoUrl: String? = null, val countries: List<String>? = null, val sectors: List<String>? = null, val stages: List<String>? = null, val ticketSizeMin: Long? = null,
        val ticketSizeMax: Long? = null, val teamMembers: List<Member>? = null,
    )
    @Serializable
    data class Summary(
        val reviewCount: Int, val avgStars: Double? = null, val pctRespondedFast: Double? = null, val pctUsefulFeedback: Double? = null,
        val pctFounderFriendly: Double? = null, val pctWouldPitchAgain: Double? = null,
    )
    @Serializable
    data class Entry(
        val id: String, val overallStars: Int, val respondedFast: Boolean, val usefulFeedback: Boolean, val founderFriendly: Boolean, val wouldPitchAgain: Boolean,
        val isMine: Boolean, val showName: Boolean, val comment: String? = null, val createdAt: Instant, val reviewerLabel: String,
    ) { val line get() = ReviewLine(id, overallStars, reviewerLabel, comment, createdAt) }
    @Serializable
    data class LinkedIn(
        val personName: String? = null, val headline: String? = null, val firmIndustry: String? = null, val firmSize: String? = null, val firmHq: String? = null,
        val personUrl: String? = null, val companyUrl: String? = null, val career: List<String>? = null, val firmFounded: Int? = null,
    )
}

/** One entry in Browse. */
class Listing(
    val id: String, val user: String?, val name: String, val blurb: String?, country: String?, val logo: String?, val score: String?,
    val sectors: List<String>, val stages: List<String>, val min: Long? = null, val max: Long? = null, val stars: Double? = null, val reviews: Int = 0,
    val hasDeck: Boolean = false, val verified: Boolean = false, countries: List<String>? = null,
    /** Kevin's match with them, and their request to meet, if any. */
    val pick: Pick? = null, val request: IntroRequest? = null,
) {
    val fit = pick?.score
    val place = country.filled?.firstOfList?.placeName
    /** An investor can be based in several countries. */
    val places = countries.orEmpty().map { it.placeName }.ifEmpty { listOfNotNull(place) }
    val chips = (stages.take(2).map { it.stageName } + sectors.take(2).map { it.sectorName } + listOfNotNull(chequeSize(min, max))).filter { it.length <= 28 }
    val status: Pair<String, (Palette) -> Color>? = when {
        request != null -> "Wants to meet" to { it.brandText }
        pick?.introAcceptedAt != null -> "Connected" to { it.good }
        pick?.introPassedAt != null -> "Declined" to { it.muted }
        pick?.introRequestedAt != null -> "Intro requested" to { it.muted }
        else -> null
    }
    private val words = (listOf(name, blurb, country, pick?.sector, pick?.country) + places + sectors + stages.map { it.stageName }).toTypedArray()
    fun matches(query: String) = query.foundIn(*words)
}

class Directory(private val book: Book, private val prefs: SharedPreferences) {
    var startups by mutableStateOf<List<StartupRow>>(emptyList()); private set
    var investors by mutableStateOf<List<InvestorRow>>(emptyList()); private set
    var ratings by mutableStateOf<Map<String, RatingRow>>(emptyMap()); private set
    var loaded by mutableStateOf(false); private set
    var problem by mutableStateOf<String?>(null); private set

    private var shown by mutableStateOf(prefs.getString("browse-view", null) ?: "Cards")
    /** Cards, List, Feed or By fit; remembered on this phone. */
    var view
        get() = shown
        set(v) { shown = v; prefs.edit().putString("browse-view", v).apply() }

    suspend fun load() {
        problem = null
        try {
            if (book.founder) coroutineScope {
                val stars = async { try { book.request { book.api.get<List<RatingRow>?>("/investor-profile/review-summaries") } } catch (_: ApiError) { null } }
                investors = book.request { book.api.get("/investor-profile/all") }
                ratings = stars.await().orEmpty().associateBy { it.investorUserId }
            } else {
                val all = mutableListOf<StartupRow>()
                var page = 1
                do {
                    val rows: List<StartupRow> = book.request { book.api.get("/ratings/startups?page=${page++}&page_size=100") }
                    all += rows
                } while (rows.size == 100)
                startups = all
            }
            loaded = true
        } catch (e: ApiError) { problem = e.message }
    }

    /** Everyone in the directory and everyone Kevin matched, best fit first. */
    fun listings(): List<Listing> {
        val matched = book.picks.orEmpty()
        val picks = matched.filter { it.matchedUserId != null }.reversed().associateBy { it.matchedUserId }
        val requests = book.requests.associateBy { it.forUserId }
        val listed = startups.distinctBy { it.userId }.map { s ->
            Listing(
                s.userId, s.userId, s.companyName.filled ?: "Unnamed company", s.oneLiner.filled, s.country, s.logoUrl, s.angelScore?.let { "Angel Score $it" },
                s.sector.parts, s.stage.parts, stars = s.communityScore.takeIf { s.ratingCount > 0 }, reviews = s.ratingCount,
                hasDeck = s.pitchDeckUrl.filled != null, verified = s.verified, pick = picks[s.userId], request = requests[s.userId],
            )
        } + investors.distinctBy { it.userId }.map { i ->
            val r = ratings[i.userId]
            Listing(
                i.userId, i.userId, i.firmName.filled ?: "Independent investor", i.bio.filled, i.country, i.logoUrl, i.investorScore?.let { "Investor Score ${it.score}" },
                i.sectors.orEmpty(), i.stages.orEmpty(), i.ticketSizeMin, i.ticketSizeMax, r?.avgStars, r?.reviewCount ?: 0,
                verified = i.verified, countries = i.countries, pick = picks[i.userId], request = requests[i.userId],
            )
        }
        val known = listed.mapTo(HashSet()) { it.id }
        return (listed + matched.filter { it.matchedUserId == null || it.matchedUserId !in known }.map { p ->
            Listing(
                "match-${p.id}", null, p.name, p.oneLiner.filled, p.country, p.logoUrl,
                p.angelScore?.let { "Angel Score $it" } ?: p.investorScore?.let { "Investor Score ${it.score}" }, p.sector.parts, p.stage.parts, pick = p,
            )
        }).sortedByDescending { it.fit ?: -1 }
    }
}

// Browse

private val views = listOf("Cards", "List", "Feed", "By fit").map { it to it }
private val cheques = listOf(
    Triple("Any", 0L, Long.MAX_VALUE), Triple("Under $100k", 0L, 100_000L), Triple("$100k – $1M", 100_000L, 1_000_000L),
    Triple("$1M – $5M", 1_000_000L, 5_000_000L), Triple("$5M+", 5_000_000L, Long.MAX_VALUE),
)

/** A search box with a button to empty it. */
@Composable
fun SearchBox(state: TextFieldState, hint: String) {
    val p = palette
    val shape = RoundedCornerShape(12.dp)
    Row(Modifier.fillMaxWidth().background(p.card, shape).border(1.dp, p.line, shape).padding(start = 14.dp), verticalAlignment = Alignment.CenterVertically) {
        Icon(painterResource(R.drawable.search), null, Modifier.size(20.dp), p.muted)
        Entry(state, hint, Modifier.weight(1f), hint, keys = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Search), boxed = false)
        if (state.text.isNotEmpty()) IconTap(R.drawable.close, "Clear search", Modifier.padding(horizontal = 2.dp)) { state.clearText() }
    }
}

@Composable
fun BrowseScreen(me: Me, book: Book) {
    val p = palette
    val directory = book.directory
    val founder = book.founder
    WhileShown(book) { coroutineScope { if (!directory.loaded) async { directory.load() }; book.loadIfOld() } }
    val query = rememberTextFieldState()
    var mine by rememberSaveable { mutableStateOf(false) }
    var deck by rememberSaveable { mutableStateOf(false) }
    var stage by rememberSaveable { mutableStateOf("") }
    var sector by rememberSaveable { mutableStateOf("") }
    var country by rememberSaveable { mutableStateOf("") }
    var cheque by rememberSaveable { mutableIntStateOf(0) }
    val typed = query.typed
    val filtering = mine || deck || stage.isNotEmpty() || sector.isNotEmpty() || country.isNotEmpty() || cheque > 0 || typed.isNotEmpty()
    fun clear() { query.clearText(); mine = false; deck = false; stage = ""; sector = ""; country = ""; cheque = 0 }

    val all = remember(directory.startups, directory.investors, directory.ratings, book.picks, book.requests) { directory.listings() }
    val c = cheques[cheque]
    val shown = remember(all, mine, deck, stage, sector, country, cheque, typed) {
        all.filter { l ->
            (!mine || l.pick != null || l.request != null) && (!deck || l.hasDeck) &&
                (stage.isEmpty() || l.stages.any { Options.stage(stage, it) }) && (sector.isEmpty() || l.sectors.any { Options.sector(sector, it) }) &&
                (country.isEmpty() || country in l.places) &&
                (cheque == 0 || ((l.min != null || l.max != null) && (l.min ?: 0) < c.third && (l.max ?: Long.MAX_VALUE) >= c.second)) &&
                (typed.isEmpty() || l.matches(typed))
        }
    }
    // Free accounts see two investors besides their matches.
    val locked = remember(all, me.paid) {
        if (founder && !me.paid) all.filter { it.pick == null && it.request == null }.drop(2).mapTo(HashSet()) { it.id } else emptySet()
    }
    val rows = shown.filter { it.id !in locked }
    var choosing by rememberSaveable { mutableStateOf<String?>(null) }
    val at = rememberLazyListState()

    TabFrame({ coroutineScope { async { directory.load() }; book.load() } }) {
        LazyColumn(Modifier.fillMaxSize(), at, PaddingValues(start = 18.dp, end = 18.dp, top = 8.dp, bottom = 28.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
            item("title") {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(if (founder) "Browse investors" else "Browse startups", Modifier.weight(1f), style = serif(34))
                    IconTap(R.drawable.view, "View") { choosing = "View" }
                }
            }
            item("search") { SearchBox(query, "Search name, sector or country") }
            item("filters") {
                Row(Modifier.horizontalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                    FilterPill("Your matches", mine) { mine = !mine }
                    FilterPill(stage.ifEmpty { "Stage" }, stage.isNotEmpty(), true) { choosing = "Stage" }
                    FilterPill(sector.ifEmpty { "Sector" }, sector.isNotEmpty(), true) { choosing = "Sector" }
                    FilterPill(country.ifEmpty { "Country" }, country.isNotEmpty(), true) { choosing = "Country" }
                    if (founder) FilterPill(if (cheque == 0) "Cheque size" else c.first, cheque > 0, true) { choosing = "Cheque size" }
                    else FilterPill("Has deck", deck) { deck = !deck }
                    if (filtering) Quiet("Clear", Modifier.padding(horizontal = 6.dp)) { clear() }
                }
            }
            if (!directory.loaded) item("wait") { Waiting(directory.problem, Modifier.fillMaxWidth().padding(top = 120.dp)) { directory.load() } }
            else {
                directory.problem?.let { item("problem") { Bad(it) } }
                if (shown.isEmpty()) item("none") {
                    Column(Modifier.padding(top = 12.dp), Arrangement.spacedBy(12.dp)) {
                        Muted(if (filtering) "Nothing matches those filters." else if (founder) "No investors yet." else "No startups yet.", size = 15)
                        if (filtering) Pill("Clear filters", primary = false) { clear() }
                    }
                } else {
                    content(rows, directory.view, book, p)
                    if (rows.size < shown.size) item("plan") { Muted("The Free plan shows your matches and two more investors.") }
                }
            }
        }
    }

    fun any(options: List<String>) = listOf("" to "Any") + options.map { it to it }
    val close = { choosing = null }
    when (choosing) {
        "View" -> PickList("View", directory.view, views, close) { directory.view = it }
        // The usual stages and sectors only, and only those someone here has. Search finds the rest.
        "Stage" -> PickList("Stage", stage, any(Options.stages.map { it.stageName }.filter { s -> all.any { l -> l.stages.any { Options.stage(s, it) } } }), close) { stage = it }
        "Sector" -> PickList("Sector", sector, any(Options.sectors.filter { s -> all.any { l -> l.sectors.any { Options.sector(s, it) } } }), close) { sector = it }
        "Country" -> PickList("Country", country, any(all.flatMap { it.places }.filter { it.length <= 28 }.distinct().sorted()), close) { country = it }
        "Cheque size" -> PickList("Cheque size", cheque, cheques.mapIndexed { i, x -> i to x.first }, close) { cheque = it }
    }
}

private fun LazyListScope.content(rows: List<Listing>, view: String, book: Book, p: Palette) {
    fun open(l: Listing) {
        if (l.user != null) book.nav.open(if (book.founder) Page.Investor(l.user) else Page.Startup(l.user)) else book.opened = l.pick?.id
    }
    fun list(rows: List<Listing>) = items(rows, { it.id }) { l ->
        Column { ListingRow(l, Modifier.clickable(role = Kind.Button) { open(l) }.padding(vertical = 3.dp)); HorizontalDivider(Modifier.padding(top = 11.dp), color = palette.line) }
    }
    fun group(title: String, color: Color, fits: (Int?) -> Boolean) {
        val some = rows.filter { fits(it.fit) }
        if (some.isEmpty()) return
        item(title) { Text("$title · ${some.size}".uppercase(), Modifier.padding(top = 8.dp), color, style = eyebrow) }
        list(some)
    }
    when (view) {
        "List" -> list(rows)
        "Feed" -> items(rows, { it.id }) { l ->
            Card(Modifier.clip(RoundedCornerShape(16.dp)).clickable(role = Kind.Button) { open(l) }) {
                ListingRow(l)
                val why = l.pick?.reasoning.filled
                if (why != null) Text(buildAnnotatedString { withStyle(SpanStyle(palette.brandText)) { append("Kevin · ") }; append(why) }, style = ui(15))
                else l.blurb?.let { Text(it, maxLines = 5, overflow = TextOverflow.Ellipsis, style = ui(15)) }
            }
        }
        "By fit" -> {
            group("Strong fit", p.good) { it != null && it >= 80 }
            group("Worth a look", p.star) { it in 40..79 }
            group("Outside your fit", p.muted) { it != null && it < 40 }
            group("Not matched yet", p.muted) { it == null }
        }
        else -> items(rows, { it.id }) { l -> ListingCard(l) { open(l) } }
    }
}

@Composable
private fun NameLine(l: Listing, size: Int, lines: Int) = Row(horizontalArrangement = Arrangement.spacedBy(5.dp), verticalAlignment = Alignment.CenterVertically) {
    Text(l.name, Modifier.weight(1f, fill = false), maxLines = lines, overflow = TextOverflow.Ellipsis, style = ui(size, 600))
    if (l.verified) Icon(painterResource(R.drawable.verified), "Verified", Modifier.size(16.dp), palette.good)
}

@Composable
private fun ListingRow(l: Listing, modifier: Modifier = Modifier) = Row(modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
    Tile(l.name, l.logo, 40.dp)
    Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
        NameLine(l, 16, 1)
        val s = l.status
        val line = s?.first ?: (l.chips.take(2) + listOfNotNull(l.place)).joinToString(" · ")
        if (line.isNotEmpty()) Text(line, color = s?.second?.invoke(palette) ?: palette.muted, maxLines = 1, overflow = TextOverflow.Ellipsis, style = ui(13))
    }
    l.pick?.criteria?.let { CriteriaShort(it) }
}

@Composable
private fun ListingCard(l: Listing, open: () -> Unit) = Card(Modifier.clip(RoundedCornerShape(16.dp)).clickable(role = Kind.Button, onClick = open)) {
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
        Tile(l.name, l.logo)
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            NameLine(l, 17, 2)
            val line = listOfNotNull(l.place, l.score).joinToString(" · ")
            if (line.isNotEmpty()) Muted(line, size = 13, maxLines = 2)
        }
        l.pick?.criteria?.let { Chip(it.short, criteriaColor(it)) }
    }
    l.blurb?.let { Text(it, maxLines = 4, overflow = TextOverflow.Ellipsis, style = ui(15)) }
    if (l.status != null || l.chips.isNotEmpty() || l.stars != null || l.hasDeck) Flow {
        l.status?.let { (text, color) -> Chip(text, color(palette)) }
        l.chips.forEach { Chip(it) }
        l.stars?.let { Chip("★ ${it.oneDecimal} (${l.reviews})", palette.star) }
        if (l.hasDeck) Chip("Deck")
    }
}

// One startup or investor

/** Kevin's match with them, or their request to meet. */
@Composable
private fun MatchCard(user: String, book: Book) {
    val r = book.requests.firstOrNull { it.forUserId == user }
    val pick = book.picks?.firstOrNull { it.matchedUserId == user }
    if (r != null) Card(fill = palette.feature) {
        Text("They want to connect with you", style = serif(23))
        Pill("Review", Modifier.fillMaxWidth()) { book.opened = r.id }
    } else if (pick != null) Card(fill = palette.feature) {
        Text((pick.criteria?.text ?: "Why it fits you").uppercase(), color = palette.steel, style = eyebrow)
        pick.reasoning.filled?.let { Text(it, style = ui(15)) }
        val open = pick.introRequestedAt == null
        Pill(if (open) "Introduce us" else if (pick.introAcceptedAt != null) "Connected" else if (pick.introPassedAt != null) "Declined" else "Intro requested", Modifier.fillMaxWidth(), primary = open) { book.opened = pick.id }
    }
}

@Composable
fun PageHeader(name: String, logo: String?, meta: List<String?>) = Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
    Tile(name, logo, 60.dp)
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(name, style = serif(30))
        val line = meta.mapNotNull { it.filled }.joinToString(" · ")
        if (line.isNotEmpty()) Muted(line)
    }
}

private class StartupView(val detail: StartupDetail, val mine: MyStartupReview?)

@Composable
fun StartupPage(id: String, book: Book) {
    val here = LocalShown.current
    val web = LocalUriHandler.current
    var problem by remember { mutableStateOf<String?>(null) }
    suspend fun load() {
        problem = null
        try {
            coroutineScope {
                val mine = async { try { book.request { book.api.get<MyStartupReview>("/ratings/startups/$id/mine") } } catch (_: ApiError) { null } }
                val d: StartupDetail = book.request { book.api.get("/ratings/startups/$id") }
                here.data = StartupView(d, mine.await())
            }
        } catch (e: ApiError) { problem = if (e.status == 404) "This startup isn't listed any more." else e.message }
    }
    LaunchedEffect(id) { load() }
    PageFrame(back = { book.nav.close(here) }) {
        val view = here.data as? StartupView ?: return@PageFrame Waiting(problem, Modifier.fillMaxWidth().padding(top = 180.dp), ::load)
        val d = view.detail
        val s = d.profile
        PageHeader(s.companyName.filled ?: "Unnamed company", s.logoUrl, listOf(s.sector, s.stage?.stageName, s.country?.placeName))
        s.oneLiner.filled?.let { Text(it, style = ui(17)) }
        MatchCard(id, book)
        s.pitchDeckUrl.filled?.let { DeckButton(id, it, s.deckPublic ?: true, book) }
        val links = listOf("Website" to s.website, "LinkedIn" to s.companyLinkedinUrl, "X" to s.companyXUrl, "GitHub" to s.companyGithubUrl).filter { it.second.filled != null }
        if (links.isNotEmpty()) Flow(8) { links.forEach { (l, u) -> Pill(l, primary = false) { web.openUri(u.orEmpty().trim().webUrl) } } }
        d.angelRating?.let { r ->
            Card {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("Angel Score", Modifier.weight(1f), style = serif(23)); Text(r.score?.toString() ?: "–", style = serif(36)); Muted(" /100", size = 15)
                }
                Muted(if (r.score == null) "Not enough answers yet." else "Based on what the founder told us.")
            }
        } ?: d.angelScore?.let { a ->
            Card {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("Angel Score", Modifier.weight(1f), style = serif(23)); Text("${a.score}", style = serif(36)); Muted(" /100", size = 15)
                }
                a.parts.forEach { ScoreRow(it.first, it.second.toDouble(), 25.0, palette.brand) }
            }
        }
        ReviewsCard("Reviews", d.communityScore?.communityScore, d.communityScore?.ratingCount ?: 0, d.reviews.map { it.line })
        view.mine?.let { m -> Pill(if (m.review == null) "Write a review" else "Change your review", Modifier.fillMaxWidth(), primary = false) { book.nav.open(Page.RateStartup(id, m)) } }
    }
}

@Composable
fun InvestorPage(id: String, book: Book) {
    val here = LocalShown.current
    val web = LocalUriHandler.current
    var problem by remember { mutableStateOf<String?>(null) }
    suspend fun load() {
        problem = null
        try { here.data = book.request { book.api.get<InvestorDetail>("/investor-profile/public/$id") } }
        catch (e: ApiError) { problem = if (e.status == 404) "This investor isn't listed any more." else e.message }
    }
    LaunchedEffect(id) { load() }
    PageFrame(back = { book.nav.close(here) }) {
        val d = here.data as? InvestorDetail ?: return@PageFrame Waiting(problem, Modifier.fillMaxWidth().padding(top = 180.dp), ::load)
        val i = d.profile
        val li = d.linkedin
        val based = i.countries.orEmpty().joinToString { it.placeName }
        PageHeader(i.firmName.filled ?: "Independent investor", i.logoUrl, listOf(li?.personName, based))
        MatchCard(id, book)
        i.investmentThesis.filled?.let { Card { Text("Thesis", style = serif(23)); Text(it, style = ui(15)) } }
        i.bio.filled?.let { Card { Text("About", style = serif(23)); Text(it, style = ui(15)) } }
        Card {
            Text("What they invest in", style = serif(23))
            Fact("Stages", i.stages.orEmpty().joinToString { it.stageName })
            Fact("Sectors", i.sectors.orEmpty().joinToString { it.sectorName })
            Fact("Cheque size", chequeSize(i.ticketSizeMin, i.ticketSizeMax))
            Fact("Based in", based)
            Fact("Firm", listOfNotNull(li?.firmIndustry.filled, li?.firmSize.filled?.let { "$it people" }, li?.firmFounded?.let { "founded $it" }, li?.firmHq.filled).joinToString(" · "))
            Fact(li?.personName.filled ?: "Partner", li?.headline)
            Fact("Before", li?.career?.joinToString("\n"))
            Fact("Investor Score", d.investorScore?.let { "${it.score}/100" })
        }
        val team = i.teamMembers.orEmpty().filter { it.name.filled != null }
        if (team.isNotEmpty()) Card { Text("Investment team", style = serif(23)); TeamRows(team) }
        val links = listOf("Website" to i.website, "Firm LinkedIn" to li?.companyUrl, "LinkedIn" to li?.personUrl).filter { it.second.filled != null }
        if (links.isNotEmpty()) Flow(8) { links.forEach { (l, u) -> Pill(l, primary = false) { web.openUri(u.orEmpty().trim().webUrl) } } }
        val s = d.summary
        if (s.reviewCount > 0) Card {
            Text("What founders say", style = serif(23))
            listOf("Responded fast" to s.pctRespondedFast, "Gave useful feedback" to s.pctUsefulFeedback, "Founder-friendly terms" to s.pctFounderFriendly, "Would pitch again" to s.pctWouldPitchAgain)
                .forEach { (l, v) -> Fact(l, v?.let { "${it.roundToInt()}%" }) }
        }
        ReviewsCard("Reviews", s.avgStars, s.reviewCount, d.reviews.map { it.line })
        if (d.canReview) Pill(if (d.reviews.any { it.isMine }) "Change your review" else "Write a review", Modifier.fillMaxWidth(), primary = false) { book.nav.open(Page.RateInvestor(id, d)) }
        else Muted("You can review this investor once you've connected.")
    }
}

// Writing a review

/** How the reviewer appears: "TLCOM · Investor" or "Verified investor". */
@Composable
private fun NameChoice(named: String?, hidden: String?, show: Boolean, onChange: (Boolean) -> Unit) {
    if (named != null && hidden != null && named != hidden) PickField("Show me as", show, listOf(true to named, false to hidden), onChange)
}

@Composable
private fun Comment(state: TextFieldState, limit: Int) {
    LongField("Comment", state, 4)
    if (state.text.length > limit) Bad("Keep it under ${if (limit == 1000) "1,000" else "$limit"} characters.")
}

private fun stars(n: Int) = JsonPrimitive(n.takeIf { it > 0 })

@Composable
fun StartupReviewEditor(id: String, mine: MyStartupReview, book: Book) {
    val r = mine.review
    var overall by rememberSaveable { mutableIntStateOf(r?.overallStars ?: 0) }
    var team by rememberSaveable { mutableIntStateOf(r?.teamScore ?: 0) }
    var market by rememberSaveable { mutableIntStateOf(r?.marketScore ?: 0) }
    var traction by rememberSaveable { mutableIntStateOf(r?.tractionScore ?: 0) }
    var product by rememberSaveable { mutableIntStateOf(r?.productScore ?: 0) }
    val comment = rememberText(r?.comment)
    var name by rememberSaveable { mutableStateOf(r == null || r.label != mine.hiddenLabel) }
    EditPage(book.nav, "Your review", listOf(overall, team, market, traction, product, comment.typed, name), ready = overall > 0 && comment.text.length <= 500, save = {
        book.request { book.api.send("POST", "/ratings/startups/$id", JsonObject(mapOf(
            "overall_stars" to stars(overall), "team_score" to stars(team), "market_score" to stars(market), "traction_score" to stars(traction),
            "product_score" to stars(product), "comment" to JsonPrimitive(comment.typed.filled), "show_name" to JsonPrimitive(name),
        ))) }
    }) {
        Card {
            Stars("Overall", overall) { overall = it }
            HorizontalDivider(color = palette.line)
            Stars("Team", team) { team = it }; Stars("Market", market) { market = it }; Stars("Traction", traction) { traction = it }; Stars("Product", product) { product = it }
        }
        Comment(comment, 500)
        NameChoice(mine.namedLabel, mine.hiddenLabel, name) { name = it }
    }
}

@Composable
fun InvestorReviewEditor(id: String, detail: InvestorDetail, book: Book) {
    val r = detail.reviews.firstOrNull { it.isMine }
    var overall by rememberSaveable { mutableIntStateOf(r?.overallStars ?: 0) }
    var fast by rememberSaveable { mutableStateOf(r?.respondedFast ?: false) }
    var useful by rememberSaveable { mutableStateOf(r?.usefulFeedback ?: false) }
    var friendly by rememberSaveable { mutableStateOf(r?.founderFriendly ?: false) }
    var again by rememberSaveable { mutableStateOf(r?.wouldPitchAgain ?: false) }
    val comment = rememberText(r?.comment)
    var name by rememberSaveable { mutableStateOf(r?.showName ?: true) }
    EditPage(book.nav, "Your review", listOf(overall, fast, useful, friendly, again, comment.typed, name), ready = overall > 0 && comment.text.length <= 1000, save = {
        book.request { book.api.send("POST", "/investor-profile/public/$id/review", JsonObject(mapOf(
            "overall_stars" to stars(overall), "responded_fast" to JsonPrimitive(fast), "useful_feedback" to JsonPrimitive(useful),
            "founder_friendly" to JsonPrimitive(friendly), "would_pitch_again" to JsonPrimitive(again), "comment" to JsonPrimitive(comment.typed.filled), "show_name" to JsonPrimitive(name),
        ))) }
    }) {
        Card { Stars("Overall", overall) { overall = it } }
        Card {
            SwitchRow("Responded fast", fast) { fast = it }; SwitchRow("Gave useful feedback", useful) { useful = it }
            SwitchRow("Founder-friendly terms", friendly) { friendly = it }; SwitchRow("Would pitch again", again) { again = it }
        }
        Comment(comment, 1000)
        NameChoice(detail.namedLabel, detail.hiddenLabel, name) { name = it }
    }
}
