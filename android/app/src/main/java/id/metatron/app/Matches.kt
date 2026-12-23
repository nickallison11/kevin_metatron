package id.metatron.app

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role as Kind
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import kotlinx.coroutines.launch

@Composable
fun fitColor(fit: Int) = if (fit >= 80) palette.good else palette.star

// The match page

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MatchSheet(id: String, book: Book, close: () -> Unit) {
    val p = palette
    val scope = rememberCoroutineScope()
    var page by remember(id) { mutableStateOf<MatchPage?>(null) }
    var problem by remember(id) { mutableStateOf<String?>(null) }
    var busy by remember(id) { mutableStateOf(false) }
    var asking by remember(id) { mutableStateOf(false) }

    suspend fun load() {
        problem = null
        try { page = book.page(id) } catch (e: ApiError) { problem = e.message }
    }
    fun act(action: String, reason: String? = null) {
        if (busy) return
        busy = true; problem = null; asking = false
        scope.launch {
            try { book.act(id, action, reason); load() } catch (e: ApiError) { problem = e.message }
            busy = false
        }
    }
    LaunchedEffect(id) { load() }

    ModalBottomSheet(close, sheetState = rememberBottomSheetState(SheetValue.Hidden, setOf(SheetValue.Hidden, SheetValue.Expanded)), containerColor = p.bg, contentColor = p.ink) {
        Column(Modifier.fillMaxWidth().fillMaxHeight(0.94f)) {
            val m = page
            if (m != null) {
                Column(
                    Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = 18.dp).padding(bottom = 20.dp), Arrangement.spacedBy(16.dp),
                ) { MatchDetails(id, m, book) }
                Bottom(m, problem, busy, { asking = true }, ::act)
            } else Box(Modifier.fillMaxSize(), Alignment.Center) {
                problem?.let { Problem(it) { scope.launch { load() } } } ?: Loader()
            }
        }
        val m = page
        if (asking && m != null) {
            val action = if ("decline" in m.actions) "decline" else "pass"
            Dialog({ asking = false }) {
                Card(fill = p.bg) {
                    Text("What was missing?", style = serif(24))
                    Column {
                        listOf("Sector", "Stage", "Cheque size", "Region", "Traction", "Not now").forEach { r -> Choice(r) { act(action, r) } }
                        Choice(if (action == "pass") "Just pass" else "Just decline", p.muted) { act(action) }
                    }
                }
            }
        }
    }
}

@Composable
private fun Choice(text: String, color: Color = palette.ink, onClick: () -> Unit) =
    Box(Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).clickable(role = Kind.Button, onClick = onClick).defaultMinSize(minHeight = 48.dp), Alignment.CenterStart) {
        Text(text, color = color, style = ui(16, 500))
    }

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun MatchDetails(id: String, m: MatchPage, book: Book) {
    val p = palette
    val web = LocalUriHandler.current
    val context = LocalContext.current
    val c = m.card
    Row(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
        Tile(c.name, c.logoUrl, 60.dp)
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(c.name, style = serif(30))
            val meta = (c.tags + listOfNotNull(c.location.filled?.placeName)).joinToString(" · ")
            if (meta.isNotEmpty()) Muted(meta, maxLines = 3)
        }
    }
    if (m.score != null || c.score != null) Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        m.score?.let { Figure("$it%", "fit", fitColor(it)) }
        c.score?.let { Figure("$it", if (c.kind == "startup") "Angel Score" else "Investor Score", p.brandText) }
    }
    c.headline.filled?.let { Text(it, style = ui(17)) }
    m.why.filled?.let {
        Card(fill = p.feature) {
            Text((if (!m.ownContact) "Why it fits you" else if (m.side == "owner") "Your message" else "Their message").uppercase(), color = p.steel, style = eyebrow)
            Text(it)
        }
    }
    if (m.status == "accepted" && m.contact != null) Card {
        Text("CONTACT", color = p.good, style = eyebrow)
        Column {
            Quiet(m.contact.email) { web.openUri("mailto:${m.contact.email}") }
            m.contact.phone.filled?.let { n -> Quiet(n) { web.openUri("tel:" + n.filter { it == '+' || it.isDigit() }) } }
        }
    }
    val site = c.website.filled?.webUrl
    val linkedin = c.linkedinUrl.filled?.webUrl
    val deck = m.deckUrl.filled
    if (site != null || linkedin != null || deck != null) FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (deck != null) Pill("Deck", primary = false) { context.showPage(deck); book.deckOpened(id, m) }
        if (site != null) Pill("Website", primary = false) { web.openUri(site) }
        if (linkedin != null) Pill("LinkedIn", primary = false) { web.openUri(linkedin) }
    }
    val facts = c.facts.filter { it.size == 2 }
    if (facts.isNotEmpty()) Card {
        facts.forEach { (value, label) ->
            Row(Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}, Arrangement.spacedBy(16.dp)) {
                Muted(label.capital, size = 15)
                Text(if (label == "country" || label == "based in") value.placeName else value, Modifier.weight(1f), textAlign = TextAlign.End, style = ui(15, 500))
            }
        }
    } else if (c.details.isNotEmpty()) Card { c.details.forEach { Muted(it, size = 15) } } // Someone outside metatron: only what the match stored.
    c.person.filled?.replace("Founder: ", "")?.let { who ->
        Card {
            Eyebrow(if (c.kind == "startup") "Founder" else "You'd meet")
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                if (c.personPhoto != null && c.personPhoto != c.logoUrl) Tile(who, c.personPhoto, 40.dp)
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(who, style = ui(16, 600))
                    c.personHeadline.filled?.let { Muted(it) }
                    c.career.forEach { Muted(it) }
                }
            }
        }
    }
}

@Composable
private fun RowScope.Figure(value: String, label: String, color: Color) = Column(
    Modifier.weight(1f).background(color.copy(alpha = 0.13f), RoundedCornerShape(12.dp)).padding(vertical = 12.dp).semantics(mergeDescendants = true) {},
    Arrangement.spacedBy(2.dp), Alignment.CenterHorizontally,
) { Text(value, color = color, style = mono(24)); Muted(label, size = 12) }

@Composable
private fun Bottom(m: MatchPage, problem: String?, busy: Boolean, ask: () -> Unit, act: (String, String?) -> Unit) {
    val p = palette
    val status = when (m.status) {
        "requested" -> "Intro requested. Kevin will let you know when they reply."
        "accepted" -> "Intro accepted."
        "declined" -> "Declined."
        "passed" -> "Passed. Kevin will use this for your next matches."
        else -> null
    }
    if (problem == null && m.actions.isEmpty() && status == null) return
    HorizontalDivider(color = p.line)
    Column(
        Modifier.fillMaxWidth().navigationBarsPadding().padding(horizontal = 18.dp, vertical = 12.dp).semantics { liveRegion = LiveRegionMode.Polite },
        Arrangement.spacedBy(10.dp), Alignment.CenterHorizontally,
    ) {
        if (problem != null) Text(linked(problem, p.brandText), color = p.danger, textAlign = TextAlign.Center, style = ui(14))
        if (m.actions.isNotEmpty()) Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            val pass = "pass" in m.actions
            if (pass || "decline" in m.actions) Pill(if (pass) "Pass" else "Decline", primary = false, enabled = !busy, onClick = ask)
            val intro = "intro" in m.actions
            Pill(if (intro) "Introduce us" else "Accept intro", Modifier.weight(1f), busy = busy) { act(if (intro) "intro" else "accept", null) }
        } else if (status != null) Text(status, color = if (m.status == "accepted") p.good else p.muted, textAlign = TextAlign.Center, style = ui(14, 500))
    }
}

// All matches

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MatchesScreen(book: Book) {
    val here = LocalShown.current
    val close = { book.nav.close(here) }
    BackHandler(onBack = close)
    val scope = rememberCoroutineScope()
    var pulling by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxSize().background(palette.bg).safeDrawingPadding(), horizontalAlignment = Alignment.CenterHorizontally) {
        Box(Modifier.fillMaxWidth().padding(horizontal = 6.dp, vertical = 4.dp), Alignment.Center) {
            IconTap(R.drawable.back, "Back", Modifier.align(Alignment.CenterStart), close)
            Text("Your matches", style = ui(17, 600))
        }
        PullToRefreshBox(pulling, { pulling = true; scope.launch { try { book.load() } finally { pulling = false } } }, Modifier.weight(1f).widthIn(max = 720.dp)) {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(horizontal = 18.dp)) {
                items(book.picks.orEmpty(), { it.id }) { pick ->
                    MatchRow(pick) { book.opened = pick.id }
                    HorizontalDivider(color = palette.line)
                }
            }
        }
    }
}

@Composable
private fun MatchRow(pick: Pick, open: () -> Unit) =
    Row(Modifier.fillMaxWidth().clickable(role = Kind.Button, onClick = open).padding(vertical = 11.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Tile(pick.name, pick.logoUrl, 40.dp)
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Text(pick.name, maxLines = 1, overflow = TextOverflow.Ellipsis, style = ui(16, 600))
            Muted(if (pick.introRequestedAt != null) "Intro requested" else pick.tags.joinToString(" · "), size = 13, maxLines = 1)
        }
        Text("${pick.score}%", color = fitColor(pick.score), style = mono(14))
    }

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun MatchTile(pick: Pick, modifier: Modifier, open: () -> Unit) =
    Card(modifier.clip(RoundedCornerShape(16.dp)).clickable(role = Kind.Button, onClick = open)) {
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Tile(pick.name, pick.logoUrl)
            Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                Text(pick.name, maxLines = 1, overflow = TextOverflow.Ellipsis, style = ui(17, 600))
                (pick.angelScore?.let { "Angel Score $it" } ?: pick.investorScore?.let { "Investor Score ${it.score}" })?.let { Muted(it, size = 13, maxLines = 1) }
            }
            Chip("${pick.score}%", fitColor(pick.score))
        }
        Text(pick.reasoning.orEmpty(), minLines = 4, maxLines = 4, overflow = TextOverflow.Ellipsis, style = ui(15))
        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp), maxLines = 1) { pick.tags.forEach { Chip(it) } }
    }
