package id.metatron.app

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.HorizontalDivider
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import java.io.File
import java.io.IOException
import java.time.Instant
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import okhttp3.MediaType.Companion.toMediaTypeOrNull
import okhttp3.RequestBody.Companion.asRequestBody

private val deckTypes = mapOf(
    "application/pdf" to ".pdf", "application/vnd.openxmlformats-officedocument.presentationml.presentation" to ".pptx", "application/vnd.ms-powerpoint" to ".ppt",
)
private const val LARGEST = 50_000_000L

/** The founder's own pitch deck: add, replace, remove, show or hide. */
@Composable
fun DeckCard(book: Book) {
    val p = palette
    val context = LocalContext.current
    val work = book.deckWork
    val busy = work.busy
    val paid = (book.session.phase as? Session.Phase.SignedIn)?.me?.paid == true
    var removing by remember { mutableStateOf(false) }
    val pick = rememberLauncherForActivityResult(OpenDocument()) { uri ->
        if (uri != null) work.run(if (paid) "Kevin is reading" else "Uploading") { context.applicationContext.sendDeck(uri, book) }
    }
    val choose = { pick.launch(deckTypes.keys.toTypedArray()) }
    Card {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("Pitch deck", Modifier.weight(1f), style = serif(23))
            if (book.hasDeck && busy == null) {
                if (work.problem == null && book.missing.size < Pitch.sections.size) Chip("Read by Kevin", p.brandText)
                MoreMenu("Deck options", *listOfNotNull(
                    "Replace" to choose, if (paid) "Fill profile from deck" to { work.run("Kevin is reading") { book.fillFromDeck() } } else null, "Remove" to { removing = true },
                ).toTypedArray(), danger = "Remove")
            }
        }
        if (busy != null) Box(Modifier.fillMaxWidth().padding(vertical = 10.dp), Alignment.Center) { Loader(busy) }
        else if (book.hasDeck) {
            book.extras?.let { e ->
                e.deckCoverUrl.filled?.let { Picture(it) }
                val recent = book.deckViews.count { it.viewedAt > daysAgo(30) }
                val line = listOfNotNull(
                    e.deckPages?.let { "$it page${if (it == 1) "" else "s"}" }, e.deckUploadedAt?.let { "uploaded ${it.ago}" },
                    if (recent > 0) "$recent view${if (recent == 1) "" else "s"} in 30 days" else null,
                ).joinToString(" · ")
                if (line.isNotEmpty()) Muted(line)
            }
            val shown = book.startup?.deckPublic ?: true
            SwitchRow(if (shown) "Shown to investors" else "Hidden · on request", shown) { on -> work.quietly { book.showDeck(on) } }
            book.startup?.pitchDeckUrl.filled?.let { u -> Pill("Open", Modifier.fillMaxWidth(), primary = false) { context.showPage(u) } }
        } else {
            Muted("PDF or PowerPoint, up to 50 MB.", size = 15)
            Pill("Upload your deck", Modifier.fillMaxWidth()) { choose() }
        }
        work.problem?.let { Bad(it) }
    }
    if (removing) Confirm("Remove your deck?", "The file is deleted. Your pitch stays.", "Remove deck", { removing = false }) { work.run("Removing") { book.removeDeck() } }
}

/** Copied first: files from Drive and the like only arrive while they're read, and may fail. */
private suspend fun Context.sendDeck(uri: Uri, book: Book) {
    val type = contentResolver.getType(uri).orEmpty()
    val copy = File(cacheDir, "deck")
    try {
        val name = withContext(Dispatchers.IO) {
            try {
                val shown = contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { if (it.moveToFirst()) it.getString(0) else null } ?: "deck"
                val from = contentResolver.openInputStream(uri) ?: throw IOException()
                var size = 0L
                from.use { copy.outputStream().use { to ->
                    val part = ByteArray(1 shl 16)
                    while (true) {
                        val n = from.read(part)
                        if (n < 0) break
                        size += n
                        if (size > LARGEST) throw ApiError(400, "That file is over 50 MB. Save a smaller version and try again.")
                        to.write(part, 0, n)
                    }
                } }
                val ending = deckTypes[type]
                if (ending == null || deckTypes.values.any { shown.endsWith(it, ignoreCase = true) }) shown else shown + ending
            } catch (_: IOException) { throw ApiError(400, "Couldn't open that file. Try another one.") }
            catch (_: SecurityException) { throw ApiError(400, "Couldn't open that file. Try another one.") }
        }
        book.uploadDeck(name, copy.asRequestBody(type.toMediaTypeOrNull()))
    } finally { copy.delete() }
}

@Composable
fun DeckRequestCard(r: DeckRequest, book: Book) {
    val scope = rememberCoroutineScope()
    val work = remember { Work(scope) }
    Card(fill = palette.feature) {
        Text("${r.firm.filled ?: r.name.filled ?: "An investor"} would like to see your deck", style = serif(23))
        if (r.firm.filled != null) r.name.filled?.let { Muted(it) }
        r.message.filled?.let { Text(it, style = ui(15)) }
        Flow(8) {
            Pill("Share deck", busy = work.busy == "share", enabled = work.busy == null) { work.run("share") { book.answer(r, true) } }
            Pill("Decline", primary = false, busy = work.busy == "no", enabled = work.busy == null) { work.run("no") { book.answer(r, false) } }
        }
        work.problem?.let { Bad(it) }
    }
}

@Serializable private data class Access(val canView: Boolean, val requestStatus: String? = null)
@Serializable private data class OpenLink(val url: String)
@Serializable private data class Status(val status: String)

/** Kept in metatron's own storage: needs a link made for this viewer. */
private val storedDeck = Regex("/deck/[0-9a-f]{32}")

/** Opens another founder's deck, or asks for it when it's hidden. */
@Composable
fun DeckButton(startup: String, url: String, shown: Boolean, book: Book) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val work = remember { Work(scope) }
    val stored = storedDeck.containsMatchIn(url)
    /** Null when it can be opened. */
    var state by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(url, shown) {
        if (stored && !shown) try {
            val a: Access = book.request { book.api.get("/deck-requests/access/$startup") }
            state = if (a.canView) null else if (a.requestStatus == "pending" || a.requestStatus == "declined") a.requestStatus else "ask"
        } catch (_: ApiError) {}
    }
    suspend fun show() {
        if (stored) { val l: OpenLink = book.request { book.api.get("/deck-requests/open/$startup") }; context.showPage(l.url) }
        else { context.showPage(url.webUrl); try { book.api.run("/deck-views/$startup") } catch (_: ApiError) {} }
    }
    Pill(
        when (state) { "ask" -> "Request deck"; "pending" -> "Deck requested"; "declined" -> "Deck not shared"; else -> "Open deck" },
        Modifier.fillMaxWidth(), primary = false, enabled = state == null || state == "ask", busy = work.busy != null,
    ) {
        work.run {
            try {
                if (state == "ask") {
                    val s: Status = book.request { book.api.post("/deck-requests", mapOf("startup_user_id" to startup)) }
                    state = if (s.status == "approved") null else s.status
                    if (state == null) show()
                } else show()
            } catch (e: ApiError) { if (e.status == 403) state = "ask" else throw e }
        }
    }
    work.problem?.let { Bad(it) }
}

// Reviews

class ReviewLine(val id: String, val stars: Int, val label: String, val comment: String?, val at: Instant)

@Composable
fun ReviewsCard(title: String, stars: Double?, count: Int, reviews: List<ReviewLine>) = Card {
    val p = palette
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(title, Modifier.weight(1f), style = serif(23))
        if (stars != null) Text("★ ${stars.oneDecimal} ($count)", color = p.star, style = ui(15, 600))
    }
    if (reviews.isEmpty()) Muted("No reviews yet.", size = 15)
    reviews.forEach { r ->
        HorizontalDivider(color = p.line)
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text("★".repeat(r.stars.coerceIn(0, 5)), Modifier.semantics { contentDescription = "${r.stars} out of 5 stars" }, p.star)
            r.comment.filled?.let { Text(it, style = ui(15)) }
            Muted("${r.label} · ${r.at.ago}", size = 13)
        }
    }
}
