package id.metatron.app

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.PersistableBundle
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role as Kind
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable

/** Something a page holds in memory while it is open: never written to the phone, so passwords and codes can go here. */
@Suppress("UNCHECKED_CAST")
@Composable
fun <T : Any> kept(make: () -> T): T {
    val here = LocalShown.current
    return remember(here) { here.data as T? ?: make().also { here.data = it } }
}

// Rows

/** Rows in one card, with lines between them. */
@Composable
private fun Rows(note: String? = null, vararg rows: (@Composable () -> Unit)?) = Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
    val p = palette
    val shape = RoundedCornerShape(16.dp)
    Column(Modifier.fillMaxWidth().clip(shape).background(p.card).border(1.dp, p.line, shape)) {
        rows.filterNotNull().forEachIndexed { i, row -> if (i > 0) HorizontalDivider(color = p.line); row() }
    }
    if (note != null) Muted(note, Modifier.padding(horizontal = 4.dp), size = 13)
}

/** One row: a label, what it's set to, and what opens. */
@Composable
private fun Line(label: String, value: String? = null, color: Color = palette.ink, arrow: Boolean = true, onClick: (() -> Unit)? = null) = Row(
    (if (onClick != null) Modifier.clickable(role = Kind.Button, onClick = onClick) else Modifier.semantics(mergeDescendants = true) {})
        .fillMaxWidth().defaultMinSize(minHeight = 54.dp).padding(horizontal = 16.dp, vertical = 10.dp),
    Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
) {
    Text(label, if (value == null) Modifier.weight(1f) else Modifier, color)
    if (value != null) Text(value, Modifier.weight(1f), palette.muted, textAlign = TextAlign.End, maxLines = 1, overflow = TextOverflow.Ellipsis)
    if (onClick != null && arrow) Icon(painterResource(R.drawable.right), null, Modifier.size(18.dp), palette.muted)
}

// Account

private val Themes = listOf("System", "Light", "Dark")

/** Everything about the account, from the button at the top right. */
@Composable
fun AccountPage(me: Me, book: Book, session: Session) {
    val here = LocalShown.current
    val nav = book.nav
    var picking by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { session.refresh() }
    PageFrame("Account", { nav.close(here) }) {
        Rows(null,
            { Line("Name", if (me.name == me.email) "Not set" else me.name) { nav.open(Page.EditName) } },
            { Line("Email", me.email) { nav.open(Page.EditEmail) } },
        )
        Rows(null,
            { Line("Plan", me.plan) { nav.open(Page.Plan) } },
            { Line("Kevin also on", me.messagingApp ?: "Email") { nav.open(Page.KevinOn) } },
        )
        Rows(null,
            { Line("Security") { nav.open(Page.Security) } },
            { Line("Notifications") { nav.open(Page.Notifications) } },
            { Line("Intro sharing") { nav.open(Page.Sharing) } },
            if (book.founder) ({ Line("Public listing") { nav.open(Page.Listing) } }) else null,
            { Line("Theme", session.theme) { picking = true } },
        )
        Rows(null, { Line("Sign out", color = palette.danger, arrow = false) { session.signOut() } })
        Rows(null, { Line("Delete account", color = palette.danger) { nav.open(Page.DeleteAccount) } })
    }
    if (picking) PickList("Theme", session.theme, Themes.map { it to it }, { picking = false }) { session.pick(it) }
}

@Composable
fun NameEditor(me: Me, book: Book, session: Session) {
    val first = rememberText(me.firstName)
    val last = rememberText(me.lastName)
    EditPage(book.nav, "Name", listOf(first.typed, last.typed), save = {
        book.request { book.api.send("PUT", "/auth/profile", jsonOf("first_name" to first.typed, "last_name" to last.typed)) }
        session.refresh()
    }) { Field("First name", first, input = Input.Name); Field("Last name", last, input = Input.Name) }
}

private class EmailDraft { val email = TextFieldState(); val password = TextFieldState(); val code = TextFieldState(); var sent by mutableStateOf(false) }

/** The new address gets a code first. */
@Composable
fun EmailEditor(book: Book, session: Session) {
    val d = kept { EmailDraft() }
    EditPage(
        book.nav, "Change email", listOf(d.email.typed, d.sent), if (d.sent) "Confirm" else "Send code",
        if (d.sent) d.code.text.length == 6 else "@" in d.email.text && d.password.text.isNotEmpty(), last = d.sent, save = {
            if (d.sent) {
                book.request { book.api.send("PUT", "/auth/change-email/confirm", jsonOf("code" to d.code.text.toString())) }
                session.refresh()
            } else {
                book.request { book.api.changeEmail(d.email.typed, d.password.text.toString()) }
                d.sent = true
            }
        },
    ) {
        if (d.sent) {
            CodeField("Code sent to ${d.email.typed}", d.code)
            Quiet("Use another email") { d.sent = false; d.code.clearText() }
        } else {
            Field("New email", d.email, input = Input.Email)
            PasswordField("Current password", d.password)
        }
    }
}

// Kevin on WhatsApp or Telegram

private class KevinOn { var waiting by mutableStateOf<String?>(null); var link by mutableStateOf<String?>(null) }

/**
 * An account uses WhatsApp or Telegram, never both: linking one disconnects
 * the other, so switching asks first.
 */
@Composable
fun KevinOnPage(me: Me, book: Book, session: Session) {
    val here = LocalShown.current
    val web = LocalUriHandler.current
    val context = LocalContext.current
    val s = kept { KevinOn() }
    val now = me.messagingApp
    var asking by remember { mutableStateOf<String?>(null) }

    fun start(app: String) {
        s.waiting = app; s.link = null
        here.work.quietly {
            val url = book.kevinLink(app == "Telegram")
            if (s.waiting == app) s.link = url
        }
    }
    // Until the message has arrived, or the code runs out.
    LaunchedEffect(now) { if (now != null && now == s.waiting) s.waiting = null }
    WhileShown(s.waiting) {
        if (s.waiting == null) return@WhileShown
        repeat(300) { session.refresh(); delay(3000) }
        s.waiting = null
    }
    PageFrame("Kevin also on", { book.nav.close(here) }) {
        Rows(null, *listOf("WhatsApp", "Telegram").map<String, @Composable () -> Unit> { app ->
            {
                Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text(app)
                        if (app == now) Text("Connected", color = palette.good, style = ui(13))
                    }
                    if (app == now) Quiet("Message") { web.openUri(if (app == "Telegram") BuildConfig.TELEGRAM else BuildConfig.WHATSAPP) }
                    else if (app == s.waiting) Quiet("Cancel") { s.waiting = null; here.work.problem = null }
                    else Quiet(if (now == null) "Connect" else "Switch") { if (now == null) start(app) else asking = app }
                }
            }
        }.toTypedArray())
        s.waiting?.let { app ->
            Card {
                val link = s.link
                if (link != null) {
                    Text(if (app == "Telegram") "Open Kevin on Telegram and press Start." else "Open WhatsApp and send the message as it is.")
                    Pill("Open $app", Modifier.fillMaxWidth()) { web.openUri(link) }
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) { Spinner(); Muted("Waiting for your message…", size = 15) }
                } else here.work.problem?.let { Bad(it) } ?: Spinner()
            }
        }
        val place = when (me.kind) { Role.Founder -> "startup"; Role.Investor -> "investor"; Role.Connector -> "connector" }
        Rows(null, { Line("Use Kevin in your own AI") { context.showPage(BuildConfig.WEB + "/$place/kevin") } })
    }
    asking?.let { app -> Confirm("Switch to $app?", "This disconnects ${now.orEmpty()} from your account.", "Switch", { asking = null }) { start(app) } }
}

// Security

private class SecurityNote { var text by mutableStateOf<String?>(null) }

@Composable
fun SecurityPage(me: Me, book: Book, session: Session) {
    val here = LocalShown.current
    val nav = book.nav
    val note = kept { SecurityNote() }
    var asking by remember { mutableStateOf(false) }
    PageFrame("Security", { nav.close(here) }) {
        Rows(note.text, { Line("Change password") { note.text = null; nav.open(Page.EditPassword) } })
        if (me.totpEnabled) Rows(null,
            { Line("Two-factor sign-in", "On") },
            { Line("Backup codes left", "${me.backupCodesRemaining}") },
            { Line("New backup codes") { nav.open(Page.TwoFactor(TwoFactorJob.NewCodes)) } },
            { Line("Turn off", color = palette.danger) { nav.open(Page.TwoFactor(TwoFactorJob.TurnOff)) } },
        ) else Rows("Asks for a code from your authenticator app when you sign in.",
            { Line("Two-factor sign-in", "Off") },
            { Line("Set up") { nav.open(Page.TwoFactor(TwoFactorJob.SetUp)) } },
        )
        Rows(null, { Line("Sign out on every device", color = palette.danger, arrow = false) { asking = true } })
        here.work.problem?.let { Bad(it) }
    }
    if (asking) Confirm("Sign out on every device?", "This phone is signed out too.", "Sign out", { asking = false }) {
        here.work.run { book.request { book.api.run("/auth/logout-all") }; session.signOut() }
    }
}

private class PasswordDraft { val now = TextFieldState(); val new = TextFieldState() }

@Composable
fun PasswordEditor(book: Book) {
    val d = kept { PasswordDraft() }
    // Only whether something was typed: the passwords themselves stay in memory.
    EditPage(book.nav, "Change password", d.now.text.isNotEmpty() || d.new.text.isNotEmpty(), ready = d.now.text.isNotEmpty() && Passwords.ok(d.new.text), save = {
        book.request { book.api.changePassword(d.now.text.toString(), d.new.text.toString()) }
        book.nav.pages.forEach { (it.data as? SecurityNote)?.text = "Password updated. Other devices are signed out." }
    }) {
        PasswordField("Current password", d.now)
        PasswordField("New password", d.new, new = true)
        PasswordRules(d.new.text)
    }
}

enum class TwoFactorJob(val title: String, val action: String) { SetUp("Two-factor sign-in", "Turn on"), NewCodes("New backup codes", "Get new codes"), TurnOff("Turn off two-factor", "Turn off") }

private class TwoFactor {
    @Serializable class Setup(val otpauthUri: String, val secret: String)
    @Serializable class Codes(val backupCodes: List<String>)
    var setup by mutableStateOf<Setup?>(null)
    var codes by mutableStateOf<List<String>?>(null)
    var saved by mutableStateOf(false)
    val code = TextFieldState()
}

/** Setting up two-factor, new backup codes, or turning it off. */
@Composable
fun TwoFactorPage(job: TwoFactorJob, me: Me, book: Book, session: Session) {
    val here = LocalShown.current
    val context = LocalContext.current
    val s = kept { TwoFactor() }
    val busy = here.work.busy != null
    val codes = s.codes
    var copied by remember(codes) { mutableStateOf(false) }
    var leaving by remember { mutableStateOf(false) }
    val close = { book.nav.close(here) }

    fun prepare() = here.work.run { s.setup = book.request { book.api.post<TwoFactor.Setup>("/auth/2fa/setup") } }
    fun send() = here.work.run {
        val body = mapOf("code" to s.code.typed)
        try {
            if (job == TwoFactorJob.TurnOff) book.request { book.api.send("DELETE", "/auth/2fa", jsonOf("code" to s.code.typed)) }
            else s.codes = book.request { book.api.post<TwoFactor.Codes>(if (job == TwoFactorJob.SetUp) "/auth/2fa/confirm" else "/auth/2fa/backup-codes", body) }.backupCodes
        } catch (e: ApiError) { throw if (e.status == 400) ApiError(400, "That code isn't right. Try the newest one.") else e }
        session.refresh()
        if (job == TwoFactorJob.TurnOff) close()
    }
    LaunchedEffect(Unit) { if (job == TwoFactorJob.SetUp && s.setup == null) prepare() }

    // Backup codes are shown only once.
    PageFrame(if (codes != null) "Backup codes" else job.title, { if (!busy) { if (codes != null && !s.saved) leaving = true else close() } }) {
        val setup = s.setup
        if (codes != null) {
            val text = "metatron two-factor backup codes\nAccount: ${me.email}\n\nEach code signs you in once if you can't use your authenticator app.\n\n${codes.joinToString("\n")}\n"
            Text("If you lose your phone, each code signs you in once. This is the only time they're shown.")
            Card {
                SelectionContainer {
                    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        codes.chunked(2).forEach { pair -> Row { pair.forEach { Text(it, Modifier.weight(1f), style = mono(15)) } } }
                    }
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Pill(if (copied) "Copied" else "Copy", Modifier.weight(1f), primary = false) { context.copySecret(text); copied = true }
                Pill("Save or share", Modifier.weight(1f), primary = false) {
                    context.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text), null))
                }
            }
            SwitchRow("I've saved these codes", s.saved) { s.saved = it }
            Pill("Done", Modifier.fillMaxWidth(), enabled = s.saved, onClick = close)
        } else if (job == TwoFactorJob.SetUp && setup == null) {
            Waiting(here.work.problem, Modifier.fillMaxWidth().padding(top = 60.dp)) { prepare() }
        } else {
            if (setup != null) {
                Text("Add metatron to your authenticator app, then enter the 6-digit code it shows.")
                Pill("Open authenticator app", Modifier.fillMaxWidth(), primary = false) {
                    try { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(setup.otpauthUri))) }
                    catch (_: ActivityNotFoundException) { here.work.problem = "No authenticator app found on this phone. Install one, or enter the key in yours." }
                }
                Labeled("Or enter this key in the app") {
                    SelectionContainer { Text(setup.secret.chunked(4).joinToString(" "), style = mono(15)) }
                    Quiet(if (copied) "Copied" else "Copy key") { context.copySecret(setup.secret); copied = true }
                }
            }
            if (job == TwoFactorJob.NewCodes) Muted("You'll get 10 new codes. Your current backup codes will stop working.", size = 16)
            val label = if (job == TwoFactorJob.SetUp) "6-digit code" else "6-digit code, or a backup code"
            Labeled(label) {
                Entry(s.code, label, style = mono(18), keys = KeyboardOptions(
                    autoCorrectEnabled = false, keyboardType = if (job == TwoFactorJob.SetUp) KeyboardType.Number else KeyboardType.Ascii, imeAction = ImeAction.Done,
                ))
            }
            here.work.problem?.let { Bad(it) }
            val typed = s.code.text.filter { it.isLetterOrDigit() }
            val ready = typed.length == 6 && typed.all { it.isDigit() } || job != TwoFactorJob.SetUp && typed.length == 10
            Pill(job.action, Modifier.fillMaxWidth(), enabled = ready, busy = busy) { send() }
        }
    }
    if (leaving) Confirm("Leave without saving the codes?", "They won't be shown again.", "Leave", { leaving = false }) { close() }
}

/** Marked as sensitive, so the phone doesn't show it on the screen. */
private fun Context.copySecret(text: String) {
    val clip = ClipData.newPlainText("metatron", text)
    clip.description.extras = PersistableBundle().apply { putBoolean("android.content.extra.IS_SENSITIVE", true) }
    getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)
}

// Switches

/** Switches that save as they change, and go back when saving fails. */
private class Switches<T : Any>(private val book: Book, private val work: Work, private val read: String, private val write: String, private val type: KSerializer<T>) {
    var value by mutableStateOf<T?>(null); private set
    /** What the server has. */
    private var saved: T? = null

    fun load() = work.run {
        val text = book.request { book.api.authed("GET", read, null) }
        saved = try { Api.format.decodeFromString(type, text) } catch (_: IllegalArgumentException) { throw ApiError(500, "metatron sent something this app can't read. Please update the app.") }
        value = saved
    }

    /** Switches stay live while saving; the newest state is saved last. */
    fun change(to: T) {
        value = to
        work.run {
            while (value != saved) {
                val v = value ?: break
                try { book.request { book.api.send("PUT", write, Api.format.encodeToJsonElement(type, v)) }; saved = v }
                catch (e: ApiError) { value = saved; throw e }
            }
        }
    }
}

@Composable
private fun <T : Any> SwitchesPage(title: String, book: Book, read: String, write: String, type: KSerializer<T>, content: @Composable (T, (T) -> Unit) -> Unit) {
    val here = LocalShown.current
    val s = kept { Switches(book, here.work, read, write, type) }
    LaunchedEffect(Unit) { if (s.value == null) s.load() }
    PageFrame(title, { book.nav.close(here) }) {
        val value = s.value ?: return@PageFrame Waiting(here.work.problem, Modifier.fillMaxWidth().padding(top = 60.dp)) { s.load() }
        content(value, s::change)
        here.work.problem?.let { Bad(it) }
    }
}

/** A switch in `Rows`, with what it is about below its name. */
@Composable
private fun SwitchLine(label: String, on: Boolean, enabled: Boolean = true, value: String? = null, why: String? = null, onChange: (Boolean) -> Unit) = Row(
    Modifier.fillMaxWidth().toggleable(on, enabled = enabled, role = Kind.Switch, onValueChange = onChange).defaultMinSize(minHeight = 54.dp).padding(horizontal = 16.dp, vertical = 8.dp),
    Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
) {
    About(label, value, why, Modifier.weight(1f))
    Toggle(on, enabled)
}

@Composable
private fun About(label: String, value: String?, why: String?, modifier: Modifier) = Column(modifier, Arrangement.spacedBy(2.dp)) {
    Text(label)
    if (value != null) Muted(value, size = 13, maxLines = 1)
    if (why != null) Muted(why, size = 13)
}

@Serializable private data class Emails(val weeklyMatches: Boolean, val unsubscribedAll: Boolean)

@Composable
fun NotificationsPage(me: Me, book: Book, session: Session) = SwitchesPage("Notifications", book, "/subscriptions/email-preferences", "/subscriptions/email-preferences", Emails.serializer()) { e, change ->
    val push = session.push
    val turnOn = rememberPushSwitch(me, push, book.push)
    Rows(if (push.on(me)) null else "Kevin uses ${me.messagingApp ?: "email"} instead.",
        { SwitchLine("Notifications on this phone", push.on(me), book.push.busy == null) { if (it) turnOn() else book.push.run { push.turnOff(me) } } })
    book.push.problem?.let { Bad(it) }
    Rows("Every Tuesday", { SwitchLine("Weekly matches email", e.weeklyMatches && !e.unsubscribedAll, !e.unsubscribedAll) { change(e.copy(weeklyMatches = it)) } })
    Rows("Receipts and security emails still send.", { SwitchLine("Unsubscribe from all emails", e.unsubscribedAll) { change(e.copy(unsubscribedAll = it)) } })
}

@Serializable private data class PublicListing(val isPubliclyListed: Boolean)

@Composable
fun ListingPage(book: Book) = SwitchesPage("Public listing", book, "/profile", "/profile/public-listing", PublicListing.serializer()) { l, change ->
    Rows("Investors and the public can find you and leave reviews.", { SwitchLine("Show my startup in Browse", l.isPubliclyListed) { change(PublicListing(it)) } })
}

@Serializable
private data class Sharing(
    val shareName: Boolean, val shareEmail: Boolean, val sharePhone: Boolean, val shareLinkedin: Boolean,
    val phone: String? = null, val linkedinUrl: String? = null, val orgName: String? = null,
)

/** What the other side gets when an intro is accepted. */
@Composable
fun SharingPage(me: Me, book: Book) = SwitchesPage("Intro sharing", book, "/auth/intro-sharing", "/auth/intro-sharing", Sharing.serializer()) { s, change ->
    val name = listOfNotNull(me.firstName.filled, me.lastName.filled).joinToString(" ")
    val phone = s.phone.filled?.let { "+" + it.filter(Char::isDigit) }
    // Email or phone always stays on.
    val phoneOn = phone != null && s.sharePhone
    @Composable
    fun One(label: String, value: String?, on: Boolean, locked: Boolean = false, why: String? = null, set: (Boolean) -> Sharing) =
        SwitchLine(label, value.filled != null && on, value.filled != null && !locked, value.filled ?: "Not added", if (locked) why else null) { change(set(it)) }
    Rows("Kevin sends this when you accept an intro. Email or phone always stays on.",
        {
            Row(Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}.defaultMinSize(minHeight = 54.dp).padding(horizontal = 16.dp, vertical = 8.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                About(if (book.founder) "Startup name" else "Firm name", s.orgName.filled ?: "Not added", null, Modifier.weight(1f))
                Muted("Always", size = 16)
            }
        },
        { One("Your name", name, s.shareName) { s.copy(shareName = it) } },
        { One("Email", me.email, s.shareEmail, s.shareEmail && !phoneOn, if (phone == null) null else "Share your phone to hide it") { s.copy(shareEmail = it) } },
        { One("Phone", phone, s.sharePhone, phoneOn && !s.shareEmail, "Share your email to hide it") { s.copy(sharePhone = it) } },
        { One("LinkedIn", s.linkedinUrl, s.shareLinkedin) { s.copy(shareLinkedin = it) } },
    )
}

// Delete

@Composable
fun DeleteAccountPage(me: Me, book: Book, session: Session) {
    val here = LocalShown.current
    val typed = kept { TextFieldState() }
    val busy = here.work.busy != null
    PageFrame("Delete account", { if (!busy) book.nav.close(here) }) {
        Text("This removes your profile, ${if (book.founder) "pitch, " else ""}matches, calls and messages. It can't be undone.")
        if (me.paid) Text("Your ${me.plan} plan is cancelled too and ends right away.", color = palette.danger)
        Labeled("Type DELETE") {
            Entry(typed, "Type DELETE", keys = KeyboardOptions(KeyboardCapitalization.Characters, autoCorrectEnabled = false, imeAction = ImeAction.Done))
        }
        here.work.problem?.let { Bad(it) }
        Pill("Delete account", Modifier.fillMaxWidth(), enabled = typed.typed == "DELETE", busy = busy, color = palette.danger) {
            here.work.run { book.request { book.api.send("DELETE", "/auth/account") }; session.signOut() }
        }
    }
}
