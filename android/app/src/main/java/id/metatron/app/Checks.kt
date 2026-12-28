@file:UseSerializers(Dates::class)

package id.metatron.app

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import java.time.Instant
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.UseSerializers

/** Which of the investor's own criteria a startup meets. */
@Serializable
data class Criteria(
    val met: Int, val total: Int,
    /** "Meets 3 of your 4 criteria", and "3 of 4" where space is short. */
    val text: String, val short: String, val items: List<Item>,
) {
    @Serializable data class Item(val key: String, val state: String, val text: String)
}

/** What Kevin confirmed about a company, and what is only their word. */
@Serializable
data class Checks(val checked: List<Line>, val saysLabel: String, val says: List<Line>, val notFound: List<String>, val checkedAt: Instant? = null) {
    @Serializable data class Line(val text: String, val source: String? = null, val url: String? = null)
}

/** The user's own checks (GET /company-checks/me). */
@Serializable
data class OwnChecks(
    val checked: List<Checks.Line>, val claims: List<Checks.Line>, val notFound: List<String>,
    /** What to fix, when the website couldn't be checked. */
    val note: String? = null,
    val pending: Boolean, val checkedAt: Instant? = null,
)

@Composable
fun criteriaColor(c: Criteria) = if (c.met == c.total) palette.good else palette.muted

/** "3 of 4", read out in full. */
@Composable
fun CriteriaShort(c: Criteria) = Text(c.short, Modifier.clearAndSetSemantics { contentDescription = c.text }, criteriaColor(c), style = mono(14))

@Composable
fun CriteriaBox(c: Criteria) = Card(fill = palette.feature) {
    Text(c.text, style = serif(23))
    Flow(8) {
        c.items.forEach { i ->
            val yes = i.state == "yes"
            val color = if (yes) palette.brandText else palette.muted
            val said = "${i.text}, ${if (yes) "met" else if (i.state == "no") "not met" else "not known"}"
            Row(
                Modifier.background(color.copy(alpha = 0.13f), RoundedCornerShape(17.dp)).padding(horizontal = 12.dp, vertical = 7.dp).clearAndSetSemantics { contentDescription = said },
                Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
            ) {
                Icon(painterResource(if (yes) R.drawable.check else R.drawable.minus), null, Modifier.size(15.dp), color)
                Text(i.text, color = color, style = ui(14, 500))
            }
        }
    }
}

/** `own`: on the company's own profile, under its own title. */
@Composable
fun CheckLists(checked: List<Checks.Line>, saysLabel: String, says: List<Checks.Line>, notFound: List<String>, at: Instant?, own: Boolean = false) {
    val p = palette
    if (checked.isEmpty() && says.isEmpty() && notFound.isEmpty()) return
    Column(verticalArrangement = Arrangement.spacedBy(20.dp)) {
        Lines(if (own) "Confirmed" else "Checked by Kevin", R.drawable.check, p.brandText, checked, note = at?.longDay)
        Lines(saysLabel, R.drawable.chat, p.muted, says)
        Lines(if (own) "Not on your website" else "Not on their website", R.drawable.minus, p.muted, notFound.map { Checks.Line(it) }, p.muted)
    }
}

@Composable
private fun Lines(title: String, icon: Int, color: Color, lines: List<Checks.Line>, text: Color = palette.ink, note: String? = null) {
    if (lines.isEmpty()) return
    val muted = palette.muted
    Column(verticalArrangement = Arrangement.spacedBy(9.dp)) {
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
            Text(title, Modifier.weight(1f), style = ui(15, 600))
            if (note != null) Muted(note, size = 13)
        }
        lines.forEach { l ->
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Icon(painterResource(icon), null, Modifier.offset(y = 2.dp).size(17.dp), color)
                Text(l.shown(muted), Modifier.weight(1f), text, style = ui(15))
            }
        }
    }
}

/** "Backed Sky.Garden · Website", where the source opens the page. */
private fun Checks.Line.shown(muted: Color) = buildAnnotatedString {
    append(text)
    val from = source.filled ?: return@buildAnnotatedString
    withStyle(SpanStyle(muted)) { append(" · ") }
    val page = url.filled
    if (page != null) withLink(LinkAnnotation.Url(page, TextLinkStyles(SpanStyle(muted, textDecoration = TextDecoration.Underline)))) { append(from) }
    else withStyle(SpanStyle(muted)) { append(from) }
}

/**
 * What Kevin confirmed about the user, as their matches see it, so a mistake
 * can be fixed first. A new website is checked again.
 */
@Composable
fun OwnChecksCard(book: Book, website: String?, seenBy: String) = Card {
    val scope = rememberCoroutineScope()
    var own by remember { mutableStateOf<OwnChecks?>(null) }
    var busy by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    suspend fun load() {
        try { own = book.request { book.api.get("/company-checks/me") }; problem = null } catch (e: ApiError) { if (own == null) problem = e.message }
    }
    LaunchedEffect(website) {
        load()
        // A first check takes a few seconds: look again until it is done.
        while (own?.pending == true) { delay(6000); load() }
    }
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text("Checked by Kevin", style = serif(23))
        Muted("$seenBy see this")
    }
    val o = own
    if (o != null && !busy) {
        o.note?.let { Muted(it, size = 15) }
        CheckLists(o.checked, "Your website says", o.claims, o.notFound, o.checkedAt, own = true)
        if (website.filled != null && !o.pending) Pill("Check again", primary = false) {
            busy = true
            scope.launch {
                try { own = book.request { book.api.post("/company-checks/me") }; problem = null } catch (e: ApiError) { problem = e.message }
                busy = false
            }
        }
    } else if (busy || problem == null) Loader()
    problem?.let { Bad(it) }
}
