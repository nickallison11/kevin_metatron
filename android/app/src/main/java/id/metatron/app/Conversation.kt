package id.metatron.app

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.time.Instant
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable

@Serializable
data class ChatMessage(
    val id: String,
    val role: String,
    val text: String,
    val channel: String? = null,
    @Serializable(with = Dates::class) val createdAt: Instant,
) {
    val mine get() = role == "user"
    val via get() = when (channel) { "whatsapp" -> "WhatsApp"; "telegram" -> "Telegram"; else -> null }
}

/** The one conversation with Kevin, over every channel. The server keeps it. */
class Conversation(private val api: Api, private val session: Session, private val scope: CoroutineScope) {
    /** after: the newest message before this one, by the server's clock. */
    data class Pending(val text: String, val after: Instant, val failed: String? = null)

    @Serializable
    private data class Page(val messages: List<ChatMessage>, val hasMore: Boolean)

    /** Oldest first. */
    var messages by mutableStateOf<List<ChatMessage>>(emptyList())
        private set
    var hasMore by mutableStateOf(false)
        private set
    var loaded by mutableStateOf(false)
        private set
    var loadingOlder by mutableStateOf(false)
        private set
    var problem by mutableStateOf<String?>(null)
        private set

    /** The message being sent, until the server has saved it. */
    var pending by mutableStateOf<Pending?>(null)
        private set
    val waiting get() = pending != null && pending?.failed == null

    suspend fun refresh() {
        try {
            val page: Page = api.get("/kevin/conversation")
            // A gap (more new messages than one page): start again from the newest.
            val last = messages.lastOrNull()
            if (last != null && page.hasMore && page.messages.none { it.id == last.id }) messages = emptyList()
            val first = messages.isEmpty()
            merge(page.messages)
            if (first) hasMore = page.hasMore
            loaded = true; problem = null
        } catch (e: ApiError) { report(e) }
    }

    fun reload() { problem = null; scope.launch { refresh() } }

    fun loadOlder() {
        val first = messages.firstOrNull() ?: return
        if (!hasMore || loadingOlder) return
        loadingOlder = true
        scope.launch {
            try {
                val page: Page = api.get("/kevin/conversation?before=${first.id}")
                merge(page.messages); hasMore = page.hasMore
            } catch (e: ApiError) { report(e) }
            loadingOlder = false
        }
    }

    /** Carries on when the screen closes. */
    fun send(text: String) {
        if (pending != null) return
        pending = Pending(text, messages.lastOrNull()?.createdAt ?: Instant.EPOCH)
        scope.launch {
            try {
                merge(api.post<List<ChatMessage>>("/kevin/conversation", mapOf("message" to text)))
                pending = null; problem = null
            } catch (e: ApiError) {
                // The connection dropped, but Kevin may still be answering.
                if (e.maybeSent) repeat(8) {
                    refresh()
                    if (pending == null) return@launch
                    delay(4000)
                }
                pending = pending?.copy(failed = e.message)
                report(e)
            }
        }
    }

    fun retry() {
        val p = pending ?: return
        if (p.failed == null) return
        pending = null
        send(p.text)
    }

    fun discard() { if (pending?.failed != null) pending = null }

    private fun merge(new: List<ChatMessage>) {
        val known = messages.mapTo(HashSet()) { it.id }
        val fresh = new.filter { it.id !in known }
        if (fresh.isEmpty()) return
        messages = (messages + fresh).sortedWith(compareBy({ it.createdAt }, { if (it.mine) 0 else 1 }, { it.id }))
        // It arrived after all, even if we had given up on it.
        val p = pending ?: return
        if (fresh.any { it.mine && it.channel == "app" && it.text == p.text && it.createdAt > p.after }) pending = null
    }

    private fun report(e: ApiError) {
        if (e.status == 401) session.expired()
        else if (e.status != 429) problem = e.message
    }
}
