package id.metatron.app

import android.content.SharedPreferences
import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.time.Instant
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable

/** Matches, intros and the dashboard's numbers for the signed-in user. */
class Book(me: Me, val api: Api, private val session: Session, private val prefs: SharedPreferences, private val scope: CoroutineScope) {
    val role = me.kind
    private val myId = me.id
    val founder get() = role == Role.Founder

    /** Null until loaded. */
    var picks by mutableStateOf<List<Pick>?>(null); private set
    var finding by mutableStateOf(false); private set
    var requests by mutableStateOf<List<IntroRequest>>(emptyList()); private set
    var deals by mutableStateOf<List<Deal>>(emptyList()); private set
    var startup by mutableStateOf<StartupProfile?>(null); private set
    var pitch by mutableStateOf<Pitch?>(null); private set
    var investor by mutableStateOf<InvestorProfile?>(null); private set
    var logo by mutableStateOf<LogoUrls?>(null); private set
    var angel by mutableStateOf<AngelScore?>(null); private set
    var scoring by mutableStateOf(false); private set
    var community by mutableStateOf<CommunityScore?>(null); private set
    var reviews by mutableStateOf<List<Review>>(emptyList()); private set
    var deckViews by mutableStateOf<List<DeckView>>(emptyList()); private set
    var rating by mutableStateOf<Pair<Double, Int>?>(null); private set
    var claim by mutableStateOf<Claim?>(null); private set
    var loaded by mutableStateOf(false); private set
    var problem by mutableStateOf<String?>(null); private set

    /** The match page shown over the app. */
    var opened by mutableStateOf<String?>(null)

    private var loadedAt = Instant.EPOCH
    private var loading: Job? = null

    val openPicks get() = picks.orEmpty().filter { it.introRequestedAt == null }
    val newThisWeek get() = picks.orEmpty().count { it.isNew }
    val hasDeck get() = startup?.pitchDeckUrl.filled != null
    val missing get() = Pitch.sections.filter { (_, done) -> pitch?.let(done) != true }.map { it.first }

    /** Runs a request; a sign-in that no longer works goes to the sign-in screen. */
    suspend fun <T> request(work: suspend () -> T): T = try {
        work()
    } catch (e: ApiError) {
        if (e.status == 401) session.expired()
        throw e
    }

    suspend fun loadIfOld() { if (loadedAt < Instant.now().minusSeconds(60)) load() }

    /** One load at a time. It finishes even when the screen that asked goes away. */
    suspend fun load() {
        val now = loading?.takeIf { it.isActive } ?: scope.launch { reload() }.also { loading = it }
        now.join()
    }

    private suspend fun reload() = coroutineScope {
        problem = null
        val own = async { if (founder) loadFounder() else loadInvestor() }
        val claims = async { get<Claims>("/firm-claim") }
        loadIntros()
        own.await()
        claim = claims.await()?.suggestions?.firstOrNull { !prefs.getBoolean("claim-${it.id}", false) }
        if (problem == null) { loadedAt = Instant.now(); loaded = true }
        findMatches()
        if (founder) updateAngel()
    }

    @Serializable private data class Claims(val suggestions: List<Claim>)

    private suspend inline fun <reified T> get(path: String): T? = try {
        request { api.get<T?>(path) }
    } catch (e: ApiError) { problem = e.message; null }

    /** Fetches at the same time as the others; `keep` runs only when something came back (null = nothing there yet). */
    private inline fun <reified T> CoroutineScope.fetch(path: String, crossinline keep: (T) -> Unit) {
        launch {
            try { request { api.get<T?>(path) }?.let { keep(it) } } catch (e: ApiError) { problem = e.message }
        }
    }

    private suspend fun loadIntros() = coroutineScope {
        fetch<List<Pick>>("/kevin-matches") { picks = it }
        fetch<List<IntroRequest>>("/kevin-matches/received-intros") { r -> requests = r.filter { it.introAcceptedAt == null && it.introPassedAt == null } }
        fetch<List<Deal>>("/kevin-matches/deals") { d -> deals = d.sortedWith(compareBy<Deal> { it.column }.thenByDescending { it.updatedAt }) }
    }

    private suspend fun loadFounder() = coroutineScope {
        fetch<StartupProfile>("/profile") { startup = it }
        fetch<List<Pitch>>("/pitches") { pitch = it.firstOrNull() }
        fetch<AngelScore>("/angel-score") { angel = it }
        fetch<CommunityScore>("/ratings/mine/summary") { community = it }
        fetch<List<Review>>("/ratings/mine") { reviews = it }
        fetch<List<DeckView>>("/deck-views/mine") { deckViews = it }
        fetch<LogoUrls>("/uploads/logo") { logo = it }
    }

    @Serializable private data class Rating(val investorUserId: String, val reviewCount: Int, val avgStars: Double? = null)

    private suspend fun loadInvestor() = coroutineScope {
        fetch<InvestorProfile>("/investor-profile") { investor = it }
        fetch<LogoUrls>("/uploads/logo") { logo = it }
        fetch<List<Rating>>("/investor-profile/review-summaries") { all ->
            rating = all.firstOrNull { it.investorUserId == myId }?.let { r -> r.avgStars?.let { it to r.reviewCount } }
        }
    }

    /**
     * Like the website: founders get their first matches made here, investors'
     * are brought up to date (the server decides if it's time).
     */
    private suspend fun findMatches() {
        val now = picks ?: return
        if (founder && now.isNotEmpty()) return
        finding = true
        try { picks = request { api.post<List<Pick>>("/kevin-matches") } } catch (_: ApiError) {} finally { finding = false }
    }

    /** A new Angel Score only when there's none, or the pitch changed since. */
    private suspend fun updateAngel() {
        if (problem != null || angel?.upToDate == true) return
        scoring = true
        try { angel = request { api.post<AngelScore>("/angel-score") } } catch (_: ApiError) {} finally { scoring = false }
    }

    suspend fun page(id: String): MatchPage = request { api.get("/match-page/$id/me") }

    /** Finishes even if the match page is closed meanwhile. */
    suspend fun act(id: String, action: String, reason: String?) {
        scope.async {
            request { api.run("/match-page/$id/me/act", listOfNotNull("action" to action, reason?.let { "reason" to it }).toMap()) }
        }.await()
        scope.launch { loadIntros() }
    }

    /** Shows up in the founder's deck views. */
    fun deckOpened(id: String, page: MatchPage) {
        val path = if (page.side == "recipient") "/kevin-matches/$id/view-deck" else "/deck-views/${page.otherUserId ?: return}"
        scope.launch { try { api.run(path) } catch (_: ApiError) {} }
    }

    suspend fun answer(c: Claim, step: String, body: Map<String, String>? = null) { request { api.run("/firm-claim/${c.id}$step", body) } }
    fun dismiss(c: Claim) { prefs.edit().putBoolean("claim-${c.id}", true).apply(); claim = null }

    @Serializable private data class Code(val code: String)

    /**
     * The WhatsApp or Telegram chat with a one-time code ready to send, so the
     * number or account that gets linked is always the user's own.
     */
    suspend fun kevinLink(telegram: Boolean, hello: String): String {
        val code = request { api.post<Code>(if (telegram) "/auth/telegram/link-token" else "/auth/whatsapp/link-code") }.code
        val to = Uri.parse(if (telegram) BuildConfig.TELEGRAM else BuildConfig.WHATSAPP).buildUpon()
        return (if (telegram) to.appendQueryParameter("start", code) else to.appendQueryParameter("text", "${hello}Link my metatron account: $code")).build().toString()
    }

    @Serializable private class Connection
    suspend fun aiConnected() = try { api.get<List<Connection>>("/mcp-auth/connections").isNotEmpty() } catch (_: ApiError) { false }
}
