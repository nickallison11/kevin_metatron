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
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import okhttp3.RequestBody

/** What to do now, picked by the server. The dashboard shows it. */
@Serializable
data class NextStep(val title: String, val detail: String? = null, val action: Action? = null, val status: List<Status> = emptyList()) {
    /** Where the button goes: match, edit, kevin, profile or matches. */
    @Serializable data class Action(val to: String, val label: String, val value: String? = null)
    @Serializable data class Status(val text: String, val ok: Boolean)
}

/** Matches, intros and the dashboard's numbers for the signed-in user. */
class Book(me: Me, val api: Api, val session: Session, private val prefs: SharedPreferences, private val scope: CoroutineScope) {
    val role = me.kind
    private val myId = me.id
    val founder get() = role == Role.Founder

    /** Turning notifications on or off. */
    val push = Work(scope)

    /** Null until loaded. */
    var picks by mutableStateOf<List<Pick>?>(null); private set
    var finding by mutableStateOf(false); private set
    var requests by mutableStateOf<List<IntroRequest>>(emptyList()); private set
    var deals by mutableStateOf<List<Deal>>(emptyList()); private set
    var startup by mutableStateOf<StartupProfile?>(null); private set
    var pitch by mutableStateOf<Pitch?>(null); private set
    var investor by mutableStateOf<InvestorProfile?>(null); private set
    var logo by mutableStateOf<LogoUrls?>(null); private set
    var extras by mutableStateOf<FounderExtras?>(null); private set
    var deckRequests by mutableStateOf<List<DeckRequest>>(emptyList()); private set
    var angelRating by mutableStateOf<AngelRating?>(null); private set
    /** Why there is no score. */
    var angelNote by mutableStateOf<String?>(null); private set
    var scoring by mutableStateOf(false); private set
    var community by mutableStateOf<CommunityScore?>(null); private set
    var reviews by mutableStateOf<List<Review>>(emptyList()); private set
    var deckViews by mutableStateOf<List<DeckView>>(emptyList()); private set
    var rating by mutableStateOf<Pair<Double, Int>?>(null); private set
    var claim by mutableStateOf<Claim?>(null); private set
    var next by mutableStateOf<NextStep?>(null); private set
    var loaded by mutableStateOf(false); private set
    var problem by mutableStateOf<String?>(null); private set

    val nav = Nav(scope, if (role == Role.Connector) Tab.Kevin else Tab.Dashboard)
    val directory = Directory(this, prefs)
    val network = Network(this, scope)
    /** Changing the deck and logo goes on when the user looks at another screen. */
    val deckWork = Work(scope)
    val logoWork = Work(scope)

    /** The match page shown over the app. */
    var opened by mutableStateOf<String?>(null)

    private var loadedAt = Instant.EPOCH
    private var loading: Job? = null

    val openPicks get() = picks.orEmpty().filter { it.introRequestedAt == null }
    val newThisWeek get() = picks.orEmpty().count { it.isNew }
    val hasDeck get() = startup?.pitchDeckUrl.filled != null
    val missing get() = Pitch.sections.filter { s -> pitch?.let(s::done) != true }

    /** Runs a request; a sign-in that no longer works goes to the sign-in screen. */
    suspend fun <T> request(work: suspend () -> T): T = try {
        work()
    } catch (e: ApiError) {
        if (e.status == 401) session.expired()
        throw e
    }

    suspend fun loadIfOld() { if (loadedAt < Instant.now().minusSeconds(60)) load() else loadNext() }

    /** Without an answer the last one stays. */
    private suspend fun loadNext() {
        try { request { api.get<NextStep?>("/next-step") }?.let { next = it } } catch (_: ApiError) {}
    }

    /** One load at a time. It finishes even when the screen that asked goes away. */
    suspend fun load(fresh: Boolean = false) {
        // Something just changed: an answer already on its way may be too old.
        if (fresh) loading?.join()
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
        launch { loadNext() }
        fetch<List<Pick>>("/kevin-matches") { picks = it }
        fetch<List<IntroRequest>>("/kevin-matches/received-intros") { r -> requests = r.filter { it.introAcceptedAt == null && it.introPassedAt == null } }
        fetch<List<Deal>>("/kevin-matches/deals") { d -> deals = d.sortedWith(compareBy<Deal> { it.column }.thenByDescending { it.updatedAt }) }
    }

    private suspend fun loadFounder() = coroutineScope {
        fetch<StartupProfile>("/profile") { startup = it }
        fetch<List<Pitch>>("/pitches") { pitch = it.firstOrNull() }
        fetch<AngelRating>("/angel-score") { angelRating = it }
        fetch<CommunityScore>("/ratings/mine/summary") { community = it }
        fetch<List<Review>>("/ratings/mine") { reviews = it }
        fetch<List<DeckView>>("/deck-views/mine") { deckViews = it }
        fetch<LogoUrls>("/uploads/logo") { logo = it }
        fetch<FounderExtras>("/founder-extras") { extras = it }
        fetch<List<DeckRequest>>("/deck-requests") { r -> deckRequests = r.filter { it.status == "pending" } }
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
        loadNext()
    }

    /** A new Angel Score only when there's none, or the pitch or deck changed since. */
    private suspend fun updateAngel() {
        if (problem != null || angelRating?.upToDate == true) return
        scoring = true
        try { angelRating = request { api.post<AngelRating?>("/angel-score") }; angelNote = null }
        catch (e: ApiError) { if (e.status == 422) { angelRating = null; angelNote = e.message } }
        finally { scoring = false }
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
        val path = if (page.side == "recipient") "/kevin-matches/${page.id ?: id}/view-deck" else "/deck-views/${page.otherUserId ?: return}"
        scope.launch { try { api.run(path) } catch (_: ApiError) {} }
    }

    suspend fun answer(c: Claim, step: String, body: Map<String, String>? = null) { request { api.run("/firm-claim/${c.id}$step", body) } }
    fun dismiss(c: Claim) { prefs.edit().putBoolean("claim-${c.id}", true).apply(); claim = null }

    // Changing the profile

    /**
     * Changes some fields of the saved profile. Starts from the newest copy, so
     * anything changed on the website or by Kevin meanwhile is kept.
     */
    suspend fun save(change: Map<String, JsonElement>) {
        val path = if (founder) "/profile" else "/investor-profile"
        request {
            val saved = api.get<JsonObject?>(path).orEmpty() - "investor_score"
            api.send("PUT", path, JsonObject(saved + change))
            if (founder) startup = api.get(path) else investor = api.get(path)
        }
        changed()
    }

    suspend fun savePitch(change: Map<String, JsonElement>) {
        val id = pitch?.id
        pitch = request {
            if (id != null) api.ask("PUT", "/pitches/$id", JsonObject(change))
            else api.ask("POST", "/pitches", JsonObject(change + ("title" to JsonPrimitive(startup?.companyName.filled ?: "My startup"))))
        }
        changed()
    }

    suspend fun saveLink(field: String, value: String) {
        extras = request { api.ask("PATCH", "/founder-extras", jsonOf("field" to field, "value" to value)) }
        changed()
    }

    /** The dashboard's scores and matches build on the profile. */
    private fun changed() { loadedAt = Instant.EPOCH }

    suspend fun showDeck(on: Boolean) {
        val before = startup
        startup = before?.copy(deckPublic = on)
        try { request { api.send("PUT", "/uploads/pitch-deck/visibility", JsonObject(mapOf("public" to JsonPrimitive(on)))) } }
        catch (e: ApiError) { startup = startup?.copy(deckPublic = before?.deckPublic); throw e }
    }

    suspend fun answer(r: DeckRequest, share: Boolean) {
        request { api.run("/deck-requests/${r.id}/${if (share) "approve" else "decline"}") }
        deckRequests = deckRequests.filter { it.id != r.id }
    }

    @Serializable private data class Read(val extractionError: String? = null)
    private fun check(answer: String) {
        if (api.read<Read>(answer).extractionError != null)
            throw ApiError(422, "Your deck is saved, but Kevin couldn't read it. Try again, or fill in your pitch yourself.")
    }

    suspend fun uploadDeck(name: String, file: RequestBody) {
        val answer = request { api.upload("/uploads/pitch-deck", name, file) }
        try { request { api.run("/uploads/pitch-deck/cover") } } catch (_: ApiError) {}
        load(fresh = true)
        check(answer)
    }
    suspend fun fillFromDeck() { val answer = request { api.run("/uploads/pitch-deck/reimport") }; load(fresh = true); check(answer) }
    suspend fun removeDeck() { request { api.send("DELETE", "/uploads/pitch-deck") }; load(fresh = true) }

    suspend fun uploadLogo(file: RequestBody) { request { api.upload("/uploads/logo", "logo.png", file) }; reloadLogo() }
    suspend fun logoFromWebsite() { request { api.run("/uploads/logo/from-website") }; reloadLogo() }
    private suspend fun reloadLogo() { logo = request { api.get<LogoUrls?>("/uploads/logo") } }
    /** The server looks for a logo on a new website. */
    fun logoSoon() { if (logo?.logoUrl.filled == null) scope.launch { delay(6000); try { reloadLogo() } catch (_: ApiError) {} } }

    /** Kevin reads a website; nothing is saved. */
    suspend inline fun <reified T> fromWebsite(site: String): T =
        request { api.post<Found<T>>(if (founder) "/profile/website-fill" else "/investor-profile/website-fill", mapOf("website" to site)).found }
    @Serializable class Found<T>(val found: T)

    @Serializable private data class Code(val code: String)

    /**
     * The WhatsApp or Telegram chat with a one-time code ready to send, so the
     * number or account that gets linked is always the user's own.
     */
    suspend fun kevinLink(telegram: Boolean, hello: String = ""): String {
        val code = request { api.post<Code>(if (telegram) "/auth/telegram/link-token" else "/auth/whatsapp/link-code") }.code
        val to = Uri.parse(if (telegram) BuildConfig.TELEGRAM else BuildConfig.WHATSAPP).buildUpon()
        return (if (telegram) to.appendQueryParameter("start", code) else to.appendQueryParameter("text", "${hello}Link my metatron account: $code")).build().toString()
    }

    @Serializable private class Connection
    suspend fun aiConnected() = try { api.get<List<Connection>>("/mcp-auth/connections").isNotEmpty() } catch (_: ApiError) { false }
}
