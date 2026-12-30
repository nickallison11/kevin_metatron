package id.metatron.app

import android.content.Context
import android.content.Intent
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.PageSize
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role as Kind
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import java.time.LocalTime
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Runs while the screen is in front, and again each time the user comes back to it. */
@Composable
fun WhileShown(key: Any?, work: suspend () -> Unit) {
    val owner = LocalLifecycleOwner.current
    val now by rememberUpdatedState(work)
    LaunchedEffect(key) { owner.lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) { now() } }
}

@Composable
fun DashboardScreen(me: Me, book: Book, session: Session) {
    WhileShown(book) { book.loadIfOld() }
    val at = rememberScrollState()
    TabFrame({ book.load() }) {
        if (book.loaded) Column(
            Modifier.fillMaxSize().verticalScroll(at).padding(top = 8.dp, bottom = 28.dp), Arrangement.spacedBy(16.dp),
        ) { Content(me, book, session) { book.nav.open(Page.Matches) } }
        else Waiting(book.problem) { book.load() }
    }
}

@Composable
private fun Content(me: Me, book: Book, session: Session, seeAll: () -> Unit) {
    val p = palette
    val context = LocalContext.current
    val founder = book.founder
    val side = Modifier.padding(horizontal = 18.dp)
    // The main job is done: a deck or full pitch, or a thesis.
    val ready = if (founder) book.hasDeck || book.missing.isEmpty() else book.investor?.let { it.thesis != null && it.focused } ?: false
    val starting = me.preferredChannel != null && !(me.connected && ready)
    val name = if (founder) me.firstName.filled ?: book.startup?.companyName.filled else book.investor?.firmName.filled ?: me.firstName.filled
    val hour = LocalTime.now().hour

    Text(
        buildAnnotatedString {
            append(if (hour < 12) "Good morning" else if (hour < 18) "Good afternoon" else "Good evening")
            if (name != null) { append(", "); withStyle(SpanStyle(p.steel, fontStyle = FontStyle.Italic)) { append(name) } }
        }, side, style = serif(36),
    )
    book.problem?.let { Text(it, side, p.danger, style = ui(14)) }
    if (!founder) Box(side) { Summary(book) }
    book.claim?.let { key(it.id) { Box(side) { ClaimCard(it, book) } } }
    if (starting) Box(side) { GetStarted(me, ready, book, session, seeAll) }
    if (session.push.offer(me)) Box(side) { PushCard(me, session.push, book.push) }
    book.requests.forEachIndexed { i, r -> key(r.id) { Box(side) { Request(r, i == 0, book) } } }
    book.next?.let { if (book.requests.isEmpty() && !starting) Box(side) { NextStepCard(it, book, seeAll) } }
    Spotlight(book, seeAll)
    if (book.deals.isNotEmpty()) Box(side) { DealsCard(book) }
    if (founder) FounderCards(me, book)
    else {
        val i = book.investor
        val missing = listOf(
            "logo" to (book.logo?.logoUrl.filled != null), "firm name" to (i?.firmName.filled != null), "thesis" to (i?.thesis != null),
            "stages and sectors" to (i?.focused == true), "cheque size" to (i?.ticketSizeMin != null || i?.ticketSizeMax != null), "country" to (i?.country.filled != null),
        ).filter { !it.second }.map { it.first }
        if (missing.isNotEmpty()) Box(side) { ProgressCard("Profile", 6 - missing.size, 6, missing.first()) {
            when (missing.first()) { "logo" -> book.nav.profile(); "firm name" -> book.nav.edit(Part.Firm); "thesis" -> book.nav.edit(Part.Thesis); else -> book.nav.edit(Part.Focus) }
        } }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun NextStepCard(n: NextStep, book: Book, seeAll: () -> Unit) = Card(fill = palette.feature) {
    Text("NEXT STEP FROM KEVIN", color = palette.steel, style = eyebrow)
    Text(n.title, style = serif(27))
    n.detail?.let { Muted(it) }
    n.action?.let { a ->
        Pill(a.label) {
            val v = a.value
            when {
                a.to == "matches" -> seeAll()
                a.to == "match" && v != null -> book.opened = v
                a.to == "kevin" && v != null -> book.nav.write(v)
                a.to == "edit" && v != null -> book.nav.edit(when (v) { "thesis" -> Part.Thesis; "focus" -> Part.Focus; "company" -> Part.Company; else -> Part.PitchSection(v) })
                else -> book.nav.profile()
            }
        }
    }
    if (n.status.isNotEmpty()) FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        n.status.forEach { Chip(it.text, if (it.ok) palette.good else palette.star) }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Summary(book: Book) {
    val open = book.deals.count { it.column == Deal.Column.Requested }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (book.requests.isNotEmpty()) Chip("${book.requests.size} waiting on you", palette.brandText)
        if (open > 0) Chip("$open open intro${if (open == 1) "" else "s"}")
        if (book.newThisWeek > 0) Chip("${book.newThisWeek} new this week", palette.good)
        book.rating?.let { (stars, n) -> Chip("★ ${stars.oneDecimal} from $n founder${if (n == 1) "" else "s"}", palette.star) }
    }
}

@Composable
private fun Request(r: IntroRequest, first: Boolean, book: Book) = Card(fill = palette.feature) {
    if (first) Text((if (book.founder) "Next step from Kevin" else "Waiting on you").uppercase(), color = palette.steel, style = eyebrow)
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Tile(r.name ?: "?", r.logoUrl, fill = palette.card)
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text("${r.name ?: if (book.founder) "An investor" else "A founder"} wants to connect with you", style = serif(24))
            Muted(listOfNotNull(
                if (r.ownContact) null else r.criteria?.text, r.angelScore?.let { "Angel Score $it" }, r.sector.filled?.firstOfList,
                r.stage.filled?.stageName, r.country.filled?.placeName, r.introRequestedAt.ago,
            ).joinToString(" · "), size = 13)
        }
    }
    r.oneLiner.filled?.let { Text(it, maxLines = 3, overflow = TextOverflow.Ellipsis, style = ui(15)) }
    if (first) Muted("Reply within 48 hours to keep momentum.")
    Pill("Review") { book.opened = r.id }
}

@Composable
private fun Spotlight(book: Book, seeAll: () -> Unit) {
    val side = Modifier.padding(horizontal = 18.dp)
    val some = !book.picks.isNullOrEmpty()
    Row(side.fillMaxWidth(), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        Text("Top matches", style = serif(25))
        Muted(if (book.founder && book.newThisWeek > 0) "${book.newThisWeek} new this week" else "", Modifier.weight(1f), 13, 1)
        if (some) Quiet("See all", onClick = seeAll)
    }
    val top = book.openPicks.take(10)
    if (top.isNotEmpty()) HorizontalPager(
        rememberPagerState { top.size }, contentPadding = PaddingValues(horizontal = 18.dp), pageSpacing = 12.dp, key = { top[it].id },
        pageSize = object : PageSize {
            override fun androidx.compose.ui.unit.Density.calculateMainAxisPageSize(availableSpace: Int, pageSpacing: Int) =
                if (top.size == 1) availableSpace else (availableSpace * 0.9f).toInt()
        },
    ) { MatchTile(top[it], Modifier) { book.opened = top[it].id } }
    else Card(side) {
        if (book.finding) Box(Modifier.fillMaxWidth(), Alignment.Center) { Loader("Finding matches") }
        else Muted(
            if (!book.founder) "Kevin brings new founders every week. Sharpen your thesis to get better picks."
            else if (some) "Kevin brings new matches every week." else "No matches yet. Complete your profile so Kevin can match you.", size = 15,
        )
    }
}

/** How much of the pitch or profile is filled in, and what's next. */
@Composable
private fun ProgressCard(title: String, done: Int, total: Int, missing: String?, open: () -> Unit) = Card {
    Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
        Text(title, style = serif(23)); Text("$done/$total", color = palette.muted, style = mono(13))
    }
    Row(horizontalArrangement = Arrangement.spacedBy(5.dp)) {
        repeat(total) { Box(Modifier.weight(1f).height(5.dp).background(if (it < done) palette.brand else palette.tint, CircleShape)) }
    }
    if (missing != null) Row(verticalAlignment = Alignment.CenterVertically) {
        Muted("Missing: $missing", Modifier.weight(1f), 15); Quiet("Add it", onClick = open)
    }
}

// Intros

@Composable
private fun DealsCard(book: Book) {
    var all by rememberSaveable { mutableStateOf(false) }
    val deals = book.deals
    val other = if (book.founder) "Investor" else "Founder"
    Card {
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(if (book.founder) "Your intros" else "Your deals", style = serif(23))
            Muted(Deal.Column.entries.mapNotNull { c -> deals.count { it.column == c }.takeIf { it > 0 }?.let { "$it ${c.name.lowercase()}" } }.joinToString(" · "), size = 13)
        }
        (if (all) deals else deals.take(5)).forEach { d ->
            key(d.id) {
                Row(
                    Modifier.fillMaxWidth().clickable(role = Kind.Button) { book.opened = d.id }.padding(vertical = 3.dp),
                    Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
                ) {
                    Tile(d.name ?: other, d.logoUrl, 38.dp)
                    Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                        Text(d.name ?: other, maxLines = 1, overflow = TextOverflow.Ellipsis, style = ui(15, 600))
                        Muted(d.note(other), size = 13)
                    }
                    val color = when (d.column) { Deal.Column.Connected -> palette.good; Deal.Column.Requested -> palette.star; else -> palette.muted.copy(alpha = 0.4f) }
                    Box(Modifier.size(8.dp).background(color, CircleShape))
                }
            }
        }
        if (deals.size > 5) Quiet(if (all) "Show fewer" else "Show all ${deals.size}") { all = !all }
    }
}

// Founder

@Composable
private fun FounderCards(me: Me, book: Book) {
    val p = palette
    val context = LocalContext.current
    val side = Modifier.padding(horizontal = 18.dp)
    val total = Pitch.sections.size
    Box(side) { ProgressCard("Your pitch", total - book.missing.size, total, book.missing.firstOrNull()?.label?.lowercase()) {
        book.missing.firstOrNull()?.let { book.nav.edit(Part.PitchSection(it.key)) }
    } }
    Box(side) { book.angelRating?.let { RatingCard(it, book) } ?: AngelCard(book) }
    book.community?.let { Box(side) { CommunityCard(it, book.reviews) } }
    Card(side) {
        val recent = book.deckViews.count { it.viewedAt > daysAgo(30) }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Who viewed your deck", Modifier.weight(1f), style = serif(23))
            if (recent > 0) Muted("$recent in 30 days", size = 13)
        }
        if (book.deckViews.isEmpty()) {
            Muted(if (book.hasDeck) "No deck views yet." else "Add your deck to see who opens it.", size = 15)
            if (!book.hasDeck) Pill("Add your deck", primary = false) { book.nav.profile() }
        }
        book.deckViews.take(5).forEach { v ->
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(v.viewerOrg.filled ?: v.viewerEmail.filled ?: "Anonymous visitor", Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis, style = ui(15))
                Muted(v.viewedAt.ago, size = 15)
            }
        }
    }
    val page = "${BuildConfig.WEB}/startups/${me.id}"
    val company = book.startup?.companyName.filled ?: "my startup"
    Row(side.height(IntrinsicSize.Min), Arrangement.spacedBy(8.dp)) {
        Pill("Share", Modifier.weight(1f).fillMaxHeight(), primary = false) { context.share(page) }
        Pill("Ask for a review", Modifier.weight(1f).fillMaxHeight(), primary = false) {
            context.share(
                "Hi,\n\nI'd really value your honest take on $company. It takes two minutes: rate our team, market, traction and product here:\n\n$page\n\nThank you!",
                "Would you review $company on metatron?",
            )
        }
    }
}

private fun Context.share(text: String, subject: String? = null) = startActivity(
    Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text).putExtra(Intent.EXTRA_SUBJECT, subject), null)
)

@Composable
private fun RatingCard(r: AngelRating, book: Book) = Card {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text("Angel Score", Modifier.weight(1f), style = serif(23))
        Text(r.score?.toString() ?: "–", style = serif(40)); Muted(" /100", size = 15)
    }
    Muted(if (r.score == null) "Not enough answers yet: ${r.answered} of ${r.questions}. Your score starts at ${r.needed}." else "Based on what you told Kevin.")
    r.areas.forEach { ScoreRow(it.label, it.points.toDouble(), it.of.toDouble(), palette.brand, showsMax = true) }
    if (r.score != null && r.areas.isEmpty()) Muted("Points per area are part of Basic and Pro.")
    if (r.missing.isNotEmpty()) {
        Text("Missing answers", style = ui(14, 500))
        Flow(8) { r.missing.forEach { m -> FilterPill(m.label, false) { book.nav.edit(Part.PitchSection(m.section)) } } }
    }
}

@Composable
private fun AngelCard(book: Book) = Card {
    val p = palette
    val context = LocalContext.current
    var more by rememberSaveable { mutableStateOf(false) }
    val a = book.angel
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text("Angel Score", Modifier.weight(1f), style = serif(23))
        Text(a?.score?.toString() ?: "–", style = serif(40)); Muted(" /100", size = 15)
    }
    if (a != null) {
        val weakest = a.parts.minByOrNull { it.second }
        a.parts.forEach { ScoreRow(it.first, it.second.toDouble(), 25.0, if (it == weakest) p.star else p.brand) }
        if (weakest == null) Muted("The breakdown is part of Basic and Pro.")
        else {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Muted("${weakest.first} is holding you back.", Modifier.weight(1f)); Quiet("Improve it") { book.nav.profile() }
            }
            a.reasoning.filled?.let {
                Muted(it, maxLines = if (more) Int.MAX_VALUE else 3)
                if (it.length > 140) Quiet(if (more) "Less" else "More") { more = !more }
            }
        }
        if (book.scoring) Muted("Updating…", size = 13)
    } else if (book.scoring) Box(Modifier.fillMaxWidth(), Alignment.Center) { Loader("Scoring") }
    else Muted("Kevin scores you once your pitch is in.", size = 15)
}

@Composable
private fun CommunityCard(c: CommunityScore, reviews: List<Review>) = Card {
    val p = palette
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text("Community score", Modifier.weight(1f), style = serif(23))
        c.communityScore?.let { Text("★ ${it.oneDecimal}", color = p.star, style = ui(17, 600)) }
    }
    if (c.ratingCount == 0) Muted("No reviews yet.", size = 15)
    else {
        listOf("Team" to c.avgTeamScore, "Market" to c.avgMarketScore, "Traction" to c.avgTractionScore, "Product" to c.avgProductScore)
            .forEach { (l, v) -> if (v != null) ScoreRow(l, v, 5.0, p.star) }
        reviews.take(3).forEach { r ->
            HorizontalDivider(color = p.line)
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("★".repeat(r.overallStars.coerceIn(0, 5)), Modifier.weight(1f).semantics { contentDescription = "${r.overallStars} out of 5 stars" }, p.star)
                Chip(r.kind)
            }
            if (r.isFlagged) Muted("Flagged by Kevin, hidden from your public page.", size = 15) else r.comment.filled?.let { Text(it, style = ui(15)) }
            Muted("${r.reviewerName.filled ?: r.reviewerEmail.filled ?: "Reviewer"} · ${r.createdAt.ago}", size = 13)
        }
    }
}

// First steps for new accounts

@Composable
private fun GetStarted(me: Me, ready: Boolean, book: Book, session: Session, seeAll: () -> Unit) {
    val p = palette
    val context = LocalContext.current
    val web = LocalUriHandler.current
    val telegram = me.preferredChannel == "telegram"
    val app = if (telegram) "Telegram" else "WhatsApp"
    val investor = book.role == Role.Investor
    var link by remember { mutableStateOf<String?>(null) }
    var ai by remember { mutableStateOf(false) }
    // Coming back from WhatsApp or Telegram: see if the message arrived.
    WhileShown(me.connected) {
        if (me.connected) return@WhileShown
        if (link == null) link = try { book.kevinLink(telegram, "Hi Kevin, I just signed up on metatron. ") } catch (_: ApiError) { null }
        repeat(15) { session.refresh(); delay(4000) }
    }
    LaunchedEffect(Unit) { ai = book.aiConnected() }
    Card {
        Text("Get started with Kevin", style = serif(23))
        Step(1, if (me.connected) "Kevin is on $app" else "Say hi to Kevin on $app", me.connected) {
            link?.let { Pill("Open") { web.openUri(it) } } ?: Spinner()
        }
        HorizontalDivider(color = p.line)
        Step(2, if (investor) "Set your investment thesis" else if (me.isBasic || me.isPro) "Upload your pitch deck" else "Fill in your pitch", ready) {
            Pill("Open", primary = false) { book.nav.profile() }
        }
        HorizontalDivider(color = p.line)
        Step(3, if (investor) "See your first founders" else "See your first investor matches", false) {
            if (ready) Pill("Open", primary = false, onClick = seeAll) else Icon(painterResource(R.drawable.lock), "After step 2", tint = p.muted)
        }
        HorizontalDivider(color = p.line)
        Step(4, if (ai) "Kevin is in your AI" else "Use Kevin in your AI (optional)", ai) {
            Pill("Open", primary = false) { context.showPage(BuildConfig.WEB + if (investor) "/investor/kevin" else "/startup/kevin") }
        }
    }
}

@Composable
private fun Step(n: Int, title: String, done: Boolean, action: @Composable () -> Unit) =
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(30.dp).background(if (done) palette.brand.copy(alpha = 0.2f) else palette.tint, CircleShape), Alignment.Center) {
            if (done) Icon(painterResource(R.drawable.check), "Done", Modifier.size(16.dp), palette.brandText) else Text("$n", Modifier.clearAndSetSemantics {}, style = mono(13))
        }
        Text(title, Modifier.weight(1f), style = ui(15, 500))
        if (!done) action()
    }

// "Is this you?"

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ClaimCard(claim: Claim, book: Book) {
    val p = palette
    val scope = rememberCoroutineScope()
    val email = rememberTextFieldState()
    val code = rememberTextFieldState()
    var sent by rememberSaveable { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var done by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    val ready = claim.instant || if (sent) code.text.isNotBlank() else "@" in email.text

    fun next() {
        if (!ready || busy) return
        busy = true; problem = null
        val to = email.text.trim().toString()
        scope.launch {
            try {
                if (!claim.instant && !sent) { book.answer(claim, "/code", mapOf("email" to to)); sent = true }
                else {
                    if (claim.instant) book.answer(claim, "") else book.answer(claim, "/confirm", mapOf("email" to to, "code" to code.text.trim().toString()))
                    done = true
                    delay(1200)
                    // Matches, intros and details from the list now belong to this account.
                    book.load()
                }
            } catch (e: ApiError) { problem = e.message }
            busy = false
        }
    }
    Card {
        if (done) { Text("${claim.name} is yours", color = p.good, style = ui(17, 600)); return@Card }
        Eyebrow("Is this you?")
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) { Text(claim.name, style = ui(17, 600)); Muted(claim.domain) }
        if (!claim.instant) {
            if (sent) {
                Muted("Code sent to ${email.text}")
                Entry(code, "6-digit code", hint = "6-digit code", keys = KeyboardOptions(keyboardType = KeyboardType.Number), onKey = { next() })
            } else Entry(
                email, "Work email", hint = "you@${claim.domain}",
                keys = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Email), onKey = { next() },
            )
        }
        problem?.let { Text(it, color = p.danger, style = ui(14)) }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Pill(if (claim.instant) "Claim" else if (sent) "Confirm" else "Send code", enabled = ready, busy = busy) { next() }
            if (sent) Pill("Change email", primary = false, enabled = !busy) { sent = false; code.clearText(); problem = null }
            else Pill("Not me", primary = false, enabled = !busy) { book.dismiss(claim) }
        }
    }
}
