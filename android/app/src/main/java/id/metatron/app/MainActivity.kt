package id.metatron.app

import android.app.Application
import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.key
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.MainScope

class MetatronApp : Application() {
    lateinit var session: Session
        private set

    override fun onCreate() {
        super.onCreate()
        val scope = MainScope()
        val prefs = getSharedPreferences("metatron", MODE_PRIVATE)
        val api = Api(Vault(this), scope)
        session = Session(api, Push(this, api, prefs, scope), prefs, scope)
    }
}

class MainActivity : ComponentActivity() {
    private val session get() = (application as MetatronApp).session

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        Opened.from(intent)?.let { session.opened = it }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        // Turning the phone starts this again with the same tap.
        if (savedInstanceState == null) Opened.from(intent)?.let { session.opened = it }
        setContent { MetatronTheme(session.theme) { Root(session) } }
    }
}

@Composable
private fun Root(session: Session) {
    when (val phase = session.phase) {
        Session.Phase.Starting -> Splash { Loader() }
        Session.Phase.Unreachable -> Splash {
            Logo(56.dp)
            Text(ApiError.OFFLINE, color = palette.muted, textAlign = TextAlign.Center)
            Pill("Try again", primary = false) { session.start() }
            Quiet("Sign out") { session.signOut() }
        }
        Session.Phase.SignedOut -> when (val g = session.guest) {
            null -> SignInScreen(session)
            is Guest.SignUp -> SignUpScreen(g, session)
            is Guest.Forgot -> ForgotScreen(g, session)
        }
        is Session.Phase.SignedIn -> key(phase.me.id) { Main(phase, session) }
    }
}

@Composable
private fun Splash(content: @Composable ColumnScope.() -> Unit) = Column(
    Modifier.fillMaxSize().background(palette.bg).padding(30.dp),
    Arrangement.spacedBy(18.dp, Alignment.CenterVertically), Alignment.CenterHorizontally, content,
)
