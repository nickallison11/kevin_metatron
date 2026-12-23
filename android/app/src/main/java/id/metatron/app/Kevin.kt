package id.metatron.app

import android.text.format.DateUtils
import android.util.Patterns
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalBottomSheet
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
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role as Kind
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import kotlinx.coroutines.delay

private fun Instant.day(): LocalDate = atZone(ZoneId.systemDefault()).toLocalDate()

@Composable
fun KevinScreen(me: Me, chat: Conversation, session: Session) {
    val p = palette
    val list = rememberLazyListState()
    val owner = LocalLifecycleOwner.current
    var account by rememberSaveable { mutableStateOf(false) }

    // Messages from WhatsApp or Telegram show up while the chat is open.
    LaunchedEffect(chat) {
        owner.lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            while (true) {
                if (!chat.waiting) chat.refresh()
                delay(15_000)
            }
        }
    }
    // The list runs bottom to top, so 0 is the newest and older messages load without a jump.
    LaunchedEffect(chat.messages.lastOrNull()?.id, chat.pending) { list.animateScrollToItem(0) }

    Column(Modifier.fillMaxSize().background(p.bg).safeDrawingPadding(), horizontalAlignment = Alignment.CenterHorizontally) {
        Box(Modifier.fillMaxWidth().padding(horizontal = 6.dp, vertical = 4.dp), Alignment.Center) {
            Logo(30.dp)
            Box(
                Modifier.align(Alignment.CenterEnd).size(48.dp).clip(CircleShape).clickable(role = Kind.Button) { account = true },
                Alignment.Center,
            ) { Icon(painterResource(R.drawable.account), "Account", tint = p.brandText) }
        }
        Box(Modifier.weight(1f).widthIn(max = 720.dp).fillMaxWidth(), Alignment.Center) {
            val newest = remember(chat.messages) { chat.messages.asReversed() }
            LazyColumn(
                Modifier.fillMaxSize(), list, PaddingValues(horizontal = 16.dp, vertical = 8.dp), reverseLayout = true,
                verticalArrangement = Arrangement.spacedBy(10.dp, Alignment.Bottom),
            ) {
                if (chat.waiting) item("typing") {
                    Text("Kevin is typing…", Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = p.muted, style = ui(14))
                }
                chat.pending?.let { item("pending") { PendingBubble(it, chat) } }
                itemsIndexed(newest, { _, m -> m.id }) { i, m ->
                    val next = newest.getOrNull(i - 1)
                    val before = newest.getOrNull(i + 1)
                    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        if (before == null || before.createdAt.day() != m.createdAt.day()) Day(m.createdAt)
                        Bubble(m.text, m.mine, m.via.takeUnless { next?.via == it && next?.mine == m.mine })
                    }
                }
                if (chat.hasMore) item("older") {
                    Box(Modifier.fillMaxWidth().defaultMinSize(minHeight = 48.dp), Alignment.Center) {
                        if (chat.loadingOlder) Spinner() else Quiet("Earlier messages") { chat.loadOlder() }
                    }
                }
            }
            if (chat.messages.isEmpty() && chat.pending == null) Empty(chat)
        }
        Composer(me, chat, Modifier.widthIn(max = 720.dp))
    }
    if (account) AccountSheet(me, { account = false }, session)
}

@Composable
private fun Empty(chat: Conversation) {
    val problem = chat.problem
    if (chat.loaded) Text("Say hi to Kevin", style = serif(30))
    else if (problem == null) Loader()
    else Column(Modifier.padding(30.dp), Arrangement.spacedBy(14.dp), Alignment.CenterHorizontally) {
        Text(problem, color = palette.muted, textAlign = TextAlign.Center)
        Pill("Try again", primary = false) { chat.reload() }
    }
}

@Composable
private fun Day(at: Instant) {
    val today = LocalDate.now()
    val text = when (at.day()) {
        today -> "Today"
        today.minusDays(1) -> "Yesterday"
        else -> DateUtils.formatDateTime(
            LocalContext.current, at.toEpochMilli(),
            DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_ABBREV_MONTH or if (at.day().year == today.year) 0 else DateUtils.FORMAT_SHOW_YEAR,
        )
    }
    Box(Modifier.fillMaxWidth().padding(vertical = 6.dp), Alignment.Center) { Eyebrow(text) }
}

@Composable
private fun PendingBubble(sending: Conversation.Pending, chat: Conversation) {
    val p = palette
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(6.dp), Alignment.End) {
        Box(Modifier.alpha(if (sending.failed == null) 1f else 0.6f)) { Bubble(sending.text, true, null) }
        sending.failed?.let { why ->
            Text(linked(why, p.brandText), Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = p.danger, textAlign = TextAlign.End, style = ui(14))
            Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                Quiet("Delete") { chat.discard() }
                Quiet("Try again") { chat.retry() }
            }
        }
    }
}

@Composable
private fun Bubble(text: String, mine: Boolean, via: String?) {
    val p = palette
    val link = if (mine) Color.White else p.brandText
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(5.dp), if (mine) Alignment.End else Alignment.Start) {
        SelectionContainer(
            Modifier.widthIn(max = 310.dp).background(if (mine) p.brand else p.card, RoundedCornerShape(18.dp)).padding(horizontal = 15.dp, vertical = 11.dp)
        ) { Text(remember(text, link) { linked(text, link) }, color = if (mine) Color.White else p.ink) }
        if (via != null) Text("via $via", Modifier.padding(horizontal = 6.dp), color = p.muted, style = ui(12))
    }
}

@Composable
private fun Composer(me: Me, chat: Conversation, modifier: Modifier) {
    val p = palette
    val draft = rememberTextFieldState()
    val canSend = chat.pending == null && draft.text.isNotBlank()
    val ideas = when (me.kind) {
        Role.Founder -> listOf("Show my best match", "Prep me for a call", "Draft a follow-up")
        Role.Investor -> listOf("Show my best match", "What's new this week?")
        Role.Connector -> emptyList()
    }
    Column(modifier.fillMaxWidth().padding(vertical = 8.dp), Arrangement.spacedBy(6.dp)) {
        if (draft.text.isEmpty() && chat.pending == null && ideas.isNotEmpty()) {
            Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp), Arrangement.spacedBy(8.dp)) {
                ideas.forEach { idea ->
                    Box(Modifier.defaultMinSize(minHeight = 48.dp).clip(CircleShape).clickable(role = Kind.Button) { chat.send(idea) }, Alignment.Center) {
                        Text(idea, Modifier.background(p.tint, CircleShape).padding(horizontal = 14.dp, vertical = 9.dp), style = ui(14, 500))
                    }
                }
            }
        }
        Row(Modifier.padding(start = 16.dp, end = 8.dp), Arrangement.spacedBy(4.dp), Alignment.Bottom) {
            Entry(
                draft, "Message Kevin", Modifier.weight(1f), hint = "Message Kevin", maxLines = 5,
                keys = KeyboardOptions(KeyboardCapitalization.Sentences),
            )
            Box(
                Modifier.size(50.dp).clip(CircleShape).clickable(canSend, role = Kind.Button) { chat.send(draft.text.trim().toString()); draft.clearText() },
                Alignment.Center,
            ) {
                Box(Modifier.size(34.dp).background(if (canSend) p.brand else p.muted.copy(alpha = 0.4f), CircleShape), Alignment.Center) {
                    Icon(painterResource(R.drawable.send), "Send", Modifier.size(20.dp), tint = if (canSend) Color.White else p.bg)
                }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun AccountSheet(me: Me, close: () -> Unit, session: Session) {
    val p = palette
    ModalBottomSheet(close, containerColor = p.bg, contentColor = p.ink) {
        Column(Modifier.padding(horizontal = 18.dp).padding(bottom = 18.dp).navigationBarsPadding(), Arrangement.spacedBy(6.dp)) {
            Text(me.name, style = serif(30))
            if (me.name != me.email) Text(me.email, color = p.muted)
            Text("${me.plan} plan", color = p.muted)
            Pill("Sign out", Modifier.fillMaxWidth().padding(top = 14.dp), primary = false) { close(); session.signOut() }
        }
    }
}

private val links = Regex("(${Patterns.EMAIL_ADDRESS.pattern()})|(${Patterns.WEB_URL.pattern()})")

/** Web and email links are tappable; long ones (signed match links) are shortened. */
fun linked(text: String, color: Color): AnnotatedString = buildAnnotatedString {
    val styles = TextLinkStyles(SpanStyle(color = color, textDecoration = TextDecoration.Underline))
    var at = 0
    for (m in links.findAll(text)) {
        // A full stop or bracket after a link belongs to the sentence.
        var shown = m.value.trimEnd('.', ',', ';', ':', '!', '?', '*', '\'', '"')
        if (shown.endsWith(")") && "(" !in shown) shown = shown.dropLast(1)
        val url = when {
            m.groups[1] != null -> "mailto:$shown"
            "://" !in shown.substringBefore('?') -> "https://$shown"
            shown.startsWith("http", ignoreCase = true) -> shown
            else -> continue
        }
        append(text.substring(at, m.range.first))
        withLink(LinkAnnotation.Url(url, styles)) { append(label(shown)) }
        at = m.range.first + shown.length
    }
    append(text.substring(at))
}

private fun label(shown: String): String {
    if (shown.length <= 45) return shown
    val short = shown.substringAfter("://").substringBefore('?').substringBefore('#')
    val path = short.substringAfter('/', "")
    return short.substringBefore('/') + if (path.isEmpty()) "" else "/" + if (path.length > 13) path.take(11) + "…" else path
}
