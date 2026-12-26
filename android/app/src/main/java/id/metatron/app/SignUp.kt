package id.metatron.app

import android.content.Context
import android.telephony.TelephonyManager
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.KeyboardActionHandler
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.TextObfuscationMode
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role as Kind
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.contentType
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.withLink
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import java.util.Locale
import kotlinx.coroutines.CoroutineScope
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

// Mobile numbers

/**
 * Calling codes and number rules per country, from the same source as the
 * website (libphonenumber), in raw/phones.json.
 */
class Phones(context: Context) {
    @Serializable class Rule(val dial: String, val number: String, val prefix: String? = null, val rule: String? = null)
    class Number(val country: String, val digits: String)

    val rules: Map<String, Rule> = Json.decodeFromString(context.resources.openRawResource(R.raw.phones).bufferedReader().use { it.readText() })
    val countries = Options.countries.filter { it.first in rules }
    /** The SIM's country, else the phone's region. */
    val here = listOf(context.getSystemService(TelephonyManager::class.java)?.simCountryIso?.uppercase(Locale.ROOT), Locale.getDefault().country).firstOrNull { it in rules } ?: "ZA"
    fun dial(code: String) = "+" + rules[code]?.dial.orEmpty()

    /**
     * The full number, digits only, or null when it can't be a real one.
     * "+43 660…" works whichever country is picked.
     */
    fun number(typed: String, country: String): Number? {
        val t = typed.trim()
        val digits = t.filter { it.isDigit() }.map { it.digitToInt() }.joinToString("")
        if (t.startsWith("+") || t.startsWith("00")) {
            val all = if (t.startsWith("+")) digits else digits.drop(2)
            return (listOf(country) + countries.map { it.first }).firstNotNullOfOrNull { c ->
                val r = rules[c]?.takeIf { all.startsWith(it.dial) } ?: return@firstNotNullOfOrNull null
                national(all.drop(r.dial.length), r)?.let { Number(c, r.dial + it) }
            }
        }
        val r = rules[country] ?: return null
        return national(digits, r)?.let { Number(country, r.dial + it) }
    }

    /** Drops the 0 (or the country's own prefix) people dial at home. */
    private fun national(s: String, r: Rule): String? {
        var short = s
        r.prefix?.let { Regex("^(?:$it)").find(s) }?.let { m ->
            val groups = m.groups.drop(1)
            // Some countries turn the prefix into something else ("268$1").
            val start = if (r.rule != null && groups.isNotEmpty() && groups.last() != null) r.rule.replace(Regex("\\$(\\d)")) { m.groupValues[it.groupValues[1].toInt()] } else ""
            short = start + s.drop(m.value.length)
        }
        return listOf(short, s).firstOrNull { Regex(r.number).matches(it) }
    }
}

private fun flag(code: String) = code.map { String(Character.toChars(127397 + it.code)) }.joinToString("")

@Composable
private fun CountryCode(phones: Phones, country: String, onPick: (String) -> Unit) {
    val p = palette
    var open by remember { mutableStateOf(false) }
    val shape = RoundedCornerShape(12.dp)
    Row(
        Modifier.clip(shape).background(p.card).border(1.dp, p.line, shape).clickable(role = Kind.DropdownList) { open = true }.defaultMinSize(minHeight = 50.dp)
            .padding(start = 14.dp, end = 8.dp).clearAndSetSemantics { contentDescription = "Country code: ${country.placeName} ${phones.dial(country)}" },
        Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
    ) {
        Text(flag(country)); Text(phones.dial(country), style = ui(16, 500))
        Icon(painterResource(R.drawable.down), null, Modifier.size(18.dp), p.muted)
    }
    if (open) Dialog({ open = false }) {
        val search = rememberTextFieldState()
        val s = search.typed.lowercase()
        val found = remember(s) {
            val dial = s.removePrefix("+")
            phones.countries.filter { (c, name) -> s.isEmpty() || name.contains(s, ignoreCase = true) || c.lowercase() == s || (dial.isNotEmpty() && phones.rules[c]?.dial?.startsWith(dial) == true) }
        }
        Card(fill = p.bg) {
            SearchBox(search, "Search country or code")
            if (found.isEmpty()) Muted("No country matches “${search.typed}”.", size = 15)
            LazyColumn(Modifier.heightIn(max = 420.dp)) {
                items(found, { it.first }) { (c, name) ->
                    Row(
                        Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).clickable(role = Kind.RadioButton) { onPick(c); open = false }
                            .semantics { selected = c == country }.defaultMinSize(minHeight = 48.dp),
                        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
                    ) { Text(flag(c), Modifier.clearAndSetSemantics {}); Text(name, Modifier.weight(1f)); Muted(phones.dial(c), size = 16) }
                }
            }
        }
    }
}

// Passwords

/** Same rules as the server (password_meets_rules in auth.rs), which has the last word. */
object Passwords {
    val rules = listOf<Pair<String, (CharSequence) -> Boolean>>(
        "10+ characters" to { it.codePoints().count() >= 10 },
        "Not a common password" to { it.isNotEmpty() && !common(it.toString()) },
    )
    fun ok(p: CharSequence) = rules.all { it.second(p) }

    private val known = """
        1234567890 0123456789 0987654321 9876543210 12345678910 123456789a a123456789 1234567890a qwertyuiop qwertyuiop1 qwerty1234 qwerty12345
        qwerty123456 1q2w3e4r5t 1q2w3e4r5t6y 1qaz2wsx3edc q1w2e3r4t5 zaq12wsxcde3 asdfghjkl1 asdfghjkl; zxcvbnm123 password12 password123 password1234
        password12345 password!1 password1! passw0rd123 p@ssw0rd123 p@ssword123 passwordpassword iloveyou12 iloveyou123 iloveyou1234 abcdefghij abcdefghijk
        abc1234567 abcd123456 abcde12345 abcdef1234 letmein123 welcome123 welcome1234 changeme123 trustno1234 football123 baseball123 superman123
        starwars123 sunshine123 princess123 dragon1234 monkey1234 michael123 computer123 internet123 administrator admin12345 admin123456 useruser12
        metatron123 metatron1234 kevinkevin kevin12345 qwertyqwerty 1111111111
    """.trim().split(Regex("\\s+")).toSet()

    private fun common(p: String): Boolean {
        val s = p.lowercase().filterNot { it.isWhitespace() }
        val c = s.codePoints().toArray()
        if (s in known) return true
        for (block in 1..3) if (c.size >= block * 3 && c.indices.all { c[it] == c[it % block] }) return true
        val steps = c.toList().zipWithNext()
        if (steps.all { (a, b) -> b - a == 1 || (a == 57 && b == 48) } || steps.all { (a, b) -> a - b == 1 }) return true
        return listOf("password", "passw0rd", "p@ssw0rd", "qwerty", "letmein", "welcome", "iloveyou").any { w -> s.startsWith(w) && s.drop(w.length).none { it.isLetter() } }
    }
}

/** A password with a button to show it. `new`: choosing one, rather than typing the current one. */
@Composable
fun PasswordField(label: String, state: TextFieldState, new: Boolean = false, onGo: (() -> Unit)? = null) = Labeled(label) {
    val p = palette
    var shown by remember { mutableStateOf(false) }
    val shape = RoundedCornerShape(12.dp)
    Row(Modifier.fillMaxWidth().background(p.card, shape).border(1.dp, p.line, shape), verticalAlignment = Alignment.CenterVertically) {
        PasswordEntry(
            state, label, Modifier.weight(1f).semantics { contentType = if (new) ContentType.NewPassword else ContentType.Password },
            if (onGo == null) ImeAction.Done else ImeAction.Go, onGo?.let { go -> KeyboardActionHandler { go() } },
            mode = if (shown) TextObfuscationMode.Visible else TextObfuscationMode.RevealLastTyped, boxed = false,
        )
        IconTap(if (shown) R.drawable.eye_off else R.drawable.eye, if (shown) "Hide password" else "Show password", Modifier.padding(end = 2.dp)) { shown = !shown }
    }
}

@Composable
fun PasswordRules(password: CharSequence) = Flow(16) {
    Passwords.rules.forEach { (label, rule) ->
        val ok = rule(password)
        val color = if (ok) palette.ink else palette.muted
        Row(Modifier.clearAndSetSemantics { contentDescription = "$label, ${if (ok) "done" else "not yet"}" }, Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
            Box(Modifier.size(16.dp), Alignment.Center) {
                if (ok) Icon(painterResource(R.drawable.check), null, tint = color) else Box(Modifier.size(11.dp).border(1.dp, color, CircleShape))
            }
            Text(label, color = color, style = ui(13))
        }
    }
}

private val sixDigits = InputTransformation {
    val typed = asCharSequence().toString()
    val clean = typed.filter { it.isDigit() }.take(6)
    if (clean != typed) replace(0, length, clean)
}

/** Six digits from an email. */
@Composable
fun CodeField(label: String, state: TextFieldState) = Labeled(label) {
    Entry(
        state, label, Modifier.semantics { contentType = ContentType.SmsOtpCode }, only = sixDigits, style = mono(22).copy(letterSpacing = 6.sp),
        keys = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Done),
    )
}

// Sign-up

/** What someone without a sign-in is doing. Kept by the session, so turning the phone or reading the email loses nothing. */
sealed interface Guest {
    class SignUp(scope: CoroutineScope) : Guest {
        enum class Step { Choose, Other, Noted, Details, Verify }
        enum class Choice(val label: String, val hint: String) {
            Founder("Investors for my startup", "I'm a founder raising a round"), Investor("Startups to invest in", "I'm an investor or angel"), Other("Something else", "Tell Kevin what you're after")
        }
        var step by mutableStateOf(Step.Choose)
        var choice by mutableStateOf<Choice?>(null)
        var country by mutableStateOf("")
        var telegram by mutableStateOf(false)
        var info by mutableStateOf<String?>(null)
        val email = TextFieldState(); val note = TextFieldState(); val phone = TextFieldState(); val linkedin = TextFieldState(); val code = TextFieldState(); val password = TextFieldState()
        val work = Work(scope)
        fun go(to: Step) { work.problem = null; info = null; step = to }
    }
    class Forgot(scope: CoroutineScope, email: String) : Guest {
        val email = TextFieldState(email)
        var sent by mutableStateOf(false)
        val work = Work(scope)
    }
}

private val emailShape = Regex("[^\\s@]+@[^\\s@]+\\.[^\\s@]+")

/** Bar, scrolling content and the main button at the bottom. */
@Composable
private fun GuestFrame(back: (() -> Unit)?, close: () -> Unit, work: Work, action: String, ready: Boolean, go: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    val idle = work.busy == null
    BackHandler { if (idle) (back ?: close)() }
    Column(Modifier.fillMaxSize().background(palette.bg).safeDrawingPadding(), horizontalAlignment = Alignment.CenterHorizontally) {
        Box(Modifier.fillMaxWidth().padding(horizontal = 6.dp, vertical = 4.dp).defaultMinSize(minHeight = 48.dp), Alignment.Center) {
            if (back != null) IconTap(R.drawable.back, "Back", Modifier.align(Alignment.CenterStart)) { if (idle) back() }
            Logo(30.dp)
            IconTap(R.drawable.close, "Close", Modifier.align(Alignment.CenterEnd)) { if (idle) close() }
        }
        Column(Modifier.weight(1f).widthIn(max = 480.dp).fillMaxWidth().verticalScroll(rememberScrollState()).padding(18.dp), Arrangement.spacedBy(16.dp), content = content)
        Column(Modifier.widthIn(max = 480.dp).fillMaxWidth().padding(horizontal = 18.dp, vertical = 10.dp), Arrangement.spacedBy(10.dp)) {
            work.problem?.let { Text(linked(it, palette.brandText), Modifier.fillMaxWidth(), palette.danger, textAlign = TextAlign.Center, style = ui(14)) }
            Pill(action, Modifier.fillMaxWidth(), enabled = ready, busy = !idle, onClick = go)
        }
    }
}

@Composable
private fun Title(text: String) = Text(text, Modifier.semantics { heading() }, style = serif(34))

@Composable
private fun Option(on: Boolean, pick: () -> Unit, modifier: Modifier = Modifier.fillMaxWidth(), content: @Composable ColumnScope.() -> Unit) {
    val p = palette
    val shape = RoundedCornerShape(14.dp)
    Column(
        modifier.clip(shape).background(if (on) p.brand.copy(alpha = 0.12f) else p.card).border(1.dp, if (on) p.brand else p.line, shape).clickable(role = Kind.RadioButton, onClick = pick)
            .semantics { selected = on }.defaultMinSize(minHeight = 52.dp).padding(horizontal = 16.dp, vertical = 12.dp),
        Arrangement.spacedBy(3.dp, Alignment.CenterVertically), content = content,
    )
}

/**
 * What you're looking for, then email, number and messaging app, then the
 * emailed code and a password. Ends signed in.
 */
@Composable
fun SignUpScreen(s: Guest.SignUp, session: Session) {
    val context = LocalContext.current
    val phones = remember { Phones(context.applicationContext) }
    if (s.country.isEmpty()) s.country = phones.here
    val email = s.email.typed
    val number = remember(s.phone.typed, s.country) { phones.number(s.phone.typed, s.country) }
    // A number typed or filled in with +43 picks Austria.
    LaunchedEffect(number) { if (number != null && s.phone.typed.startsWith("+")) s.country = number.country }
    val close = { session.guest = null }

    fun next() = when (s.step) {
        Guest.SignUp.Step.Choose -> s.go(if (s.choice == Guest.SignUp.Choice.Other) Guest.SignUp.Step.Other else Guest.SignUp.Step.Details)
        Guest.SignUp.Step.Noted -> close()
        Guest.SignUp.Step.Other -> s.work.run {
            session.api.visitor("/auth/signup/interest", mapOf("email" to email, "note" to s.note.typed))
            s.go(Guest.SignUp.Step.Noted)
        }
        Guest.SignUp.Step.Details -> if (number != null) s.work.run {
            session.api.visitor("/auth/signup/start", mapOf(
                "email" to email, "phone" to number.digits, "channel" to if (s.telegram) "telegram" else "whatsapp",
                "role" to if (s.choice == Guest.SignUp.Choice.Investor) "investor" else "founder", "linkedin_url" to s.linkedin.typed,
            ))
            s.code.clearText(); s.go(Guest.SignUp.Step.Verify)
        } else {}
        Guest.SignUp.Step.Verify -> s.work.run { session.signUp(email, s.code.text.toString(), s.password.text.toString()) }
    }

    val ready = when (s.step) {
        Guest.SignUp.Step.Choose -> s.choice != null
        Guest.SignUp.Step.Other -> emailShape.matches(email) && s.note.text.isNotBlank()
        Guest.SignUp.Step.Noted -> true
        Guest.SignUp.Step.Details -> emailShape.matches(email) && number != null
        Guest.SignUp.Step.Verify -> s.code.text.length == 6 && Passwords.ok(s.password.text)
    }
    val action = when (s.step) {
        Guest.SignUp.Step.Choose, Guest.SignUp.Step.Details -> "Continue"
        Guest.SignUp.Step.Other -> "Keep me posted"
        Guest.SignUp.Step.Noted -> "Done"
        Guest.SignUp.Step.Verify -> "Create my account"
    }
    val back: (() -> Unit)? = when (s.step) {
        Guest.SignUp.Step.Verify -> ({ s.go(Guest.SignUp.Step.Details) })
        Guest.SignUp.Step.Other, Guest.SignUp.Step.Details -> ({ s.go(Guest.SignUp.Step.Choose) })
        else -> null
    }
    // Each step starts at the top.
    key(s.step) {
        GuestFrame(back, close, s.work, action, ready, ::next) {
            val count = when (s.step) { Guest.SignUp.Step.Details -> 2; Guest.SignUp.Step.Verify -> 3; Guest.SignUp.Step.Noted -> 0; else -> 1 }
            if (count > 0) Row(Modifier.padding(bottom = 10.dp).clearAndSetSemantics { contentDescription = "Step $count of 3" }, Arrangement.spacedBy(6.dp)) {
                for (i in 1..3) Box(Modifier.weight(1f).height(3.dp).background(if (i <= count) palette.brand else palette.tint, CircleShape))
            }
            when (s.step) {
                Guest.SignUp.Step.Choose -> {
                    Title("Who are you looking to meet?")
                    Muted("Pick one and Kevin takes it from there.", size = 16)
                    Guest.SignUp.Choice.entries.forEach { c -> Option(s.choice == c, { s.choice = c }) { Text(c.label, style = ui(16, 500)); Muted(c.hint, size = 13) } }
                }
                Guest.SignUp.Step.Other -> {
                    Title("What are you after?")
                    Muted("Kevin matches founders with investors today. Tell us what you need and we'll let you know.", size = 16)
                    Email(s.email)
                    LongField("What you're looking for", s.note, 4)
                }
                Guest.SignUp.Step.Noted -> { Title("Thanks, noted."); Muted("We'll email you if Kevin starts doing this. No account was created.", size = 16) }
                Guest.SignUp.Step.Details -> Details(s, phones, number != null)
                Guest.SignUp.Step.Verify -> {
                    Title("Check your email.")
                    Muted("We sent a 6-digit code to $email.", size = 16)
                    CodeField("Code from the email", s.code)
                    PasswordField("Create a password", s.password, new = true)
                    PasswordRules(s.password.text)
                    Row(horizontalArrangement = Arrangement.spacedBy(5.dp), verticalAlignment = Alignment.CenterVertically) {
                        Muted(s.info ?: "No email? Check spam, or", size = 15)
                        Quiet(if (s.info == null) "send a new code" else "Send again", enabled = s.work.busy == null) {
                            s.work.run { session.api.visitor("/auth/signup/resend", mapOf("email" to email)); s.code.clearText(); s.info = "We sent a new code." }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun Email(state: TextFieldState) = Labeled("Email address") {
    Entry(state, "Email address", Modifier.semantics { contentType = ContentType.EmailAddress }, hint = "alex@company.com", keys = Input.Email.keys)
}

@Composable
private fun Details(s: Guest.SignUp, phones: Phones, valid: Boolean) {
    Title("Let's get introduced.")
    Email(s.email)
    Labeled("Mobile number") {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            CountryCode(phones, s.country) { s.country = it }
            Entry(
                s.phone, "Mobile number", Modifier.weight(1f).semantics { contentType = ContentType.PhoneNumber }, hint = "81 234 5678",
                keys = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Phone),
            )
        }
        if (s.phone.text.length > 6 && !valid) Muted("Not a valid number yet", size = 13)
    }
    Field("Your LinkedIn · optional", s.linkedin, "linkedin.com/in/you", Input.Web)
    Labeled("Where should Kevin message you?") {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            listOf(false to "WhatsApp", true to "Telegram").forEach { (telegram, name) -> Option(s.telegram == telegram, { s.telegram = telegram }, Modifier.weight(1f)) { Text(name, style = ui(16, 500)) } }
        }
        Muted(if (s.telegram) "You'll connect Telegram from your dashboard." else "Kevin only messages you after you message him.", size = 13)
    }
    val link = TextLinkStyles(SpanStyle(palette.brandText))
    Text(buildAnnotatedString {
        append("By continuing, you agree to our ")
        withLink(LinkAnnotation.Url(BuildConfig.WEB + "/terms", link)) { append("Terms") }
        append(" and ")
        withLink(LinkAnnotation.Url(BuildConfig.WEB + "/privacy", link)) { append("Privacy Policy") }
        append(", including that we use what you share to improve matching for everyone.")
    }, color = palette.muted, style = ui(12))
}

/** The link in the email opens the website, where the new password is set. */
@Composable
fun ForgotScreen(f: Guest.Forgot, session: Session) {
    val close = { session.guest = null }
    GuestFrame(null, close, f.work, if (f.sent) "Back to sign in" else "Send reset link", f.sent || "@" in f.email.text, {
        if (f.sent) close() else f.work.run { session.api.visitor("/auth/forgot-password", mapOf("email" to f.email.typed)); f.sent = true }
    }) {
        Title("Forgot password")
        if (f.sent) {
            Text("If that email is registered, a reset link is on its way.")
            Muted("Choose a new password there, then sign in here.", size = 16)
        } else Email(f.email)
    }
}
