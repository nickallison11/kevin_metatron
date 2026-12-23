package id.metatron.app

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** Who is signed in. Lives as long as the app, so turning the phone keeps everything. */
class Session(private val api: Api, private val scope: CoroutineScope) {
    sealed interface Phase {
        data object Starting : Phase
        data object Unreachable : Phase
        data object SignedOut : Phase
        data class SignedIn(val me: Me, val chat: Conversation) : Phase
    }

    var phase by mutableStateOf<Phase>(Phase.Starting)
        private set

    /** Set while a sign-in waits for its two-factor code. */
    var partial by mutableStateOf<String?>(null)

    init { start() }

    fun start() {
        if (!api.hasSession) { phase = Phase.SignedOut; return }
        phase = Phase.Starting
        scope.launch { load() }
    }

    private suspend fun load() {
        phase = try {
            Phase.SignedIn(api.get("/auth/me"), Conversation(api, this, scope))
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

    fun signOut() {
        phase = Phase.SignedOut
        scope.launch { api.signOut() }
    }

    /** A request came back 401 even after a refresh. */
    fun expired() { phase = Phase.SignedOut }
}
