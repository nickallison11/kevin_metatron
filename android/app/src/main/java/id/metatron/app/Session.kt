package id.metatron.app

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import android.content.SharedPreferences
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.job
import kotlinx.coroutines.launch

/** Who is signed in. Lives as long as the app, so turning the phone keeps everything. */
class Session(val api: Api, val push: Push, private val prefs: SharedPreferences, private val scope: CoroutineScope) {
    sealed interface Phase {
        data object Starting : Phase
        data object Unreachable : Phase
        data object SignedOut : Phase
        data class SignedIn(val me: Me, val chat: Conversation, val book: Book) : Phase
    }

    var phase by mutableStateOf<Phase>(Phase.Starting)
        private set

    /** Set while a sign-in waits for its two-factor code. */
    var partial by mutableStateOf<String?>(null)

    /** "System", "Light" or "Dark", for this phone. */
    var theme by mutableStateOf(prefs.getString("theme", null) ?: "System")
        private set
    fun pick(theme: String) { this.theme = theme; prefs.edit().putString("theme", theme).apply() }

    /** Creating an account or resetting a password, instead of signing in. */
    var guest by mutableStateOf<Guest?>(null)
    fun startSignUp() { guest = Guest.SignUp(scope) }
    fun forgot(email: String) { guest = Guest.Forgot(scope, email) }

    /** Work for the signed-in account; it stops when they sign out. */
    private var work: CoroutineScope? = null

    init { start() }

    fun start() {
        if (!api.hasSession) { phase = Phase.SignedOut; return }
        phase = Phase.Starting
        scope.launch { load() }
    }

    private suspend fun load() {
        phase = try {
            val me: Me = api.get("/auth/me")
            val work = CoroutineScope(scope.coroutineContext + SupervisorJob(scope.coroutineContext.job)).also { work = it }
            Phase.SignedIn(me, Conversation(api, this, work), Book(me, api, this, prefs, work))
        } catch (e: ApiError) {
            if (e.status == 401) Phase.SignedOut else Phase.Unreachable
        }
    }

    suspend fun signIn(email: String, password: String) {
        val a = api.signIn(email.trim(), password)
        if (a.requires_2fa) partial = a.partialToken else load()
    }

    suspend fun signIn(code: String) {
        api.signIn2fa(code.trim(), partial ?: return)
        load()
        partial = null
    }

    suspend fun signUp(email: String, code: String, password: String) {
        try { api.signUp(email, code, password); load() }
        catch (e: ApiError) {
            // The account may exist already, with the answer lost on the way.
            if (!e.maybeSent && e.status != 404) throw e
            try { signIn(email, password) } catch (_: ApiError) { throw e }
        }
        guest = null
        // Start on the dashboard, with the first steps.
        (phase as? Phase.SignedIn)?.let { if (it.book.role != Role.Connector) it.book.nav.tab = Tab.Dashboard }
    }

    /** A notification was tapped; it opens once the account is there. */
    var opened by mutableStateOf<Opened?>(null)

    /** Work that outlives a screen, such as answering a notification. */
    fun launch(work: suspend Session.() -> Unit) { scope.launch { work() } }

    /** The account may have changed (a messaging app was linked). */
    suspend fun refresh() {
        val fresh: Me = try { api.get("/auth/me") } catch (_: ApiError) { return }
        val now = phase
        if (now is Phase.SignedIn && now.me.id == fresh.id) phase = now.copy(me = fresh)
    }

    fun signOut() {
        expired()
        scope.launch { api.signOut() }
    }

    /** A request came back 401 even after a refresh. */
    fun expired() { phase = Phase.SignedOut; work?.cancel(); work = null; push.signedOut() }
}
