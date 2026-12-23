package id.metatron.app

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.contentType
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

@Composable
fun SignInScreen(session: Session) {
    val p = palette
    val scope = rememberCoroutineScope()
    val web = LocalUriHandler.current
    val email = rememberTextFieldState()
    // Not saved with the screen's state, which Android can write to storage.
    val password = remember { TextFieldState() }
    val code = remember { TextFieldState() }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val asksCode = session.partial != null
    val ready = if (asksCode) code.text.trim().length >= 6 else "@" in email.text && password.text.isNotEmpty()

    fun submit() {
        if (!ready || busy) return
        busy = true; error = null
        scope.launch {
            try {
                if (asksCode) session.signIn(code.text.toString()) else { session.signIn(email.text.toString(), password.text.toString()); password.clearText() }
            } catch (e: ApiError) {
                error = when {
                    e.status == 401 && !asksCode -> "That email and password don't match."
                    e.status == 401 -> { session.partial = null; code.clearText(); "That took too long. Please sign in again." }
                    e.status == 400 && asksCode -> "That code isn't right. Try the newest one."
                    e.message == "account suspended" -> "This account is suspended. Write to hello@metatron.id."
                    else -> e.message
                }
            }
            busy = false
        }
    }

    Column(
        Modifier.fillMaxSize().background(p.bg).safeDrawingPadding().verticalScroll(rememberScrollState()).padding(18.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Column(Modifier.widthIn(max = 480.dp).fillMaxWidth(), Arrangement.spacedBy(16.dp)) {
            Spacer(Modifier.height(8.dp))
            Logo(52.dp)
            Text(
                buildAnnotatedString {
                    append("Good to ")
                    withStyle(SpanStyle(color = p.steel, fontStyle = FontStyle.Italic)) { append("see you.") }
                },
                Modifier.padding(top = 20.dp, bottom = 8.dp), style = serif(44),
            )
            if (asksCode) {
                Labeled("Code from your authenticator app, or a backup code") {
                    Entry(
                        code, "Code", Modifier.semantics { contentType = ContentType.SmsOtpCode }, hint = "123456",
                        keys = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Ascii, imeAction = ImeAction.Go), onKey = { submit() },
                    )
                }
            } else {
                Labeled("Email address") {
                    Entry(
                        email, "Email address", Modifier.semantics { contentType = ContentType.Username + ContentType.EmailAddress }, hint = "you@company.com",
                        keys = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Email, imeAction = ImeAction.Next),
                    )
                }
                Labeled("Password") {
                    PasswordEntry(password, "Password", Modifier.semantics { contentType = ContentType.Password }, onKey = { submit() })
                }
            }
            error?.let { Text(it, color = p.danger, style = ui(14)) }
            Pill("Sign in", Modifier.fillMaxWidth().padding(top = 6.dp), enabled = ready, busy = busy) { submit() }
            if (asksCode) {
                Quiet("Use another account", Modifier.fillMaxWidth()) { session.partial = null; code.clearText(); error = null }
            } else {
                // On the website until the app has its own screens for these.
                Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
                    Quiet("Forgot password?") { web.openUri(BuildConfig.WEB + "/auth/forgot-password") }
                    Quiet("Create account") { web.openUri(BuildConfig.WEB + "/auth/signup") }
                }
            }
        }
    }
}

@Composable
private fun Labeled(label: String, content: @Composable () -> Unit) =
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) { Text(label, style = ui(14, 500)); content() }
