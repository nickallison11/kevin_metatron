package id.metatron.app

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.FlowRowScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role as Kind
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog

/** The choices the website offers. */
object Options {
    val stages = listOf("idea", "pre-seed", "seed", "series-a", "series-b", "series-c", "growth", "profitable")
    val sectors = listOf("Fintech", "SaaS", "Healthcare", "Climate", "AI", "Consumer", "Enterprise", "Developer tools", "Crypto", "Hardware", "Other")
    val regions = listOf("Global", "Africa", "Asia", "Europe", "Latin America", "Middle East", "North America", "Oceania")

    /** Words other sources use for the same sector. */
    private val words = mapOf(
        "Fintech" to listOf("fintech", "financial", "payments", "insurtech"), "SaaS" to listOf("saas", "software"),
        "Healthcare" to listOf("health", "healthcare", "healthtech", "medtech", "medical", "biotech"),
        "Climate" to listOf("climate", "cleantech", "energy", "sustainability"), "AI" to listOf("ai", "artificial intelligence", "machine learning"),
        "Developer tools" to listOf("developer", "devtools"), "Crypto" to listOf("crypto", "blockchain", "web3"), "Hardware" to listOf("hardware", "robotics"),
    )

    /** "Blockchain / Web3" counts as Crypto; "retail" does not count as AI. */
    fun sector(sector: String, text: String): Boolean {
        val t = " " + text.lowercase().map { if (it.isLetterOrDigit()) it else ' ' }.joinToString("") + " "
        return (words[sector] ?: listOf(sector.lowercase())).any { " $it " in t }
    }
    fun stage(a: String, b: String) = a.lowercase().filter { it.isLetterOrDigit() } == b.lowercase().filter { it.isLetterOrDigit() }

    private const val CODES = "AF AL DZ AD AO AG AR AM AU AT AZ BS BH BD BB BE BZ BJ BT BO BA BW BR BN BG BF BI CV KH CM CA TD CL CN CO KM CG CR HR CY CZ DK DJ DM DO EC EG SV GQ EE SZ ET FJ FI FR GA GM GE DE GH GR GD GT GN GW GY HN HU IS IN ID IQ IE IL IT JM JP JO KZ KE KI KW KG LA LV LB LS LR LI LT LU MG MW MY MV MT MH MR MU MX FM MD MC MN ME MA MZ NA NR NP NL NZ NE NG MK NO OM PK PW PA PG PY PE PH PL PT QA RO RW KN LC VC WS SM ST SA SN RS SC SL SG SK SI SB ZA ES LK SR SE CH TW TJ TZ TH TL TG TO TT TN TR TM TV UG UA AE GB US UY UZ VU VN ZM"
    val countries by lazy { CODES.split(" ").map { it to it.placeName }.sortedBy { it.second } }
}

/** A page over the tabs: a bar with Back, then scrolling content. */
@Composable
fun PageFrame(title: String = "", back: () -> Unit, action: @Composable () -> Unit = {}, content: @Composable ColumnScope.() -> Unit) {
    BackHandler(onBack = back)
    Column(Modifier.fillMaxSize().background(palette.bg).safeDrawingPadding(), horizontalAlignment = Alignment.CenterHorizontally) {
        Box(Modifier.fillMaxWidth().padding(horizontal = 6.dp, vertical = 4.dp).defaultMinSize(minHeight = 48.dp), Alignment.Center) {
            IconTap(R.drawable.back, "Back", Modifier.align(Alignment.CenterStart), back)
            Text(title, Modifier.padding(horizontal = 84.dp), maxLines = 1, overflow = TextOverflow.Ellipsis, style = ui(17, 600))
            Box(Modifier.align(Alignment.CenterEnd)) { action() }
        }
        Column(
            Modifier.weight(1f).widthIn(max = 720.dp).fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 18.dp).padding(top = 8.dp, bottom = 28.dp),
            Arrangement.spacedBy(16.dp), content = content,
        )
    }
}

/**
 * Edits one part of something. It stays open, with what was typed, until the
 * save worked. `form` is everything the user can change here, to notice when
 * leaving would lose it. Without `last` the page stays open for a next step.
 */
@Composable
fun EditPage(nav: Nav, title: String, form: Any?, action: String = "Save", ready: Boolean = true, last: Boolean = true, save: suspend () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    val here = LocalShown.current
    val busy = here.work.busy != null
    val before = rememberSaveable { form.toString() }
    var leaving by remember { mutableStateOf(false) }
    PageFrame(title, { if (!busy) { if (form.toString() == before) nav.close(here) else leaving = true } }, {
        if (busy) Box(Modifier.size(48.dp), Alignment.Center) { Spinner() }
        else Quiet(action, Modifier.padding(end = 6.dp), if (ready) palette.brandText else palette.muted, ready) {
            here.work.run { if (form.toString() != before) save(); if (last) nav.close(here) }
        }
    }) {
        here.work.problem?.let { Bad(it) }
        content()
    }
    if (leaving) Confirm("Leave without saving?", null, "Leave", { leaving = false }) { nav.close(here) }
}

/** Something that went wrong. A link in it can be tapped. */
@Composable
fun Bad(text: String) = Text(linked(text, palette.brandText), color = palette.danger, style = ui(14))

@Composable
fun Labeled(label: String, content: @Composable () -> Unit) = Column(verticalArrangement = Arrangement.spacedBy(8.dp)) { Text(label, style = ui(14, 500)); content() }

enum class Input(val keys: KeyboardOptions) {
    Text(KeyboardOptions(capitalization = KeyboardCapitalization.Sentences)),
    Name(KeyboardOptions(autoCorrectEnabled = false, capitalization = KeyboardCapitalization.Words)),
    Web(KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Uri)),
    Email(KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Email)),
}

@Composable
fun Field(label: String, state: TextFieldState, hint: String = "", input: Input = Input.Text) = Labeled(label) { Entry(state, label, hint = hint, keys = input.keys) }

@Composable
fun LongField(label: String, state: TextFieldState, lines: Int = 6) = Labeled(label) { Entry(state, label, maxLines = Int.MAX_VALUE, minLines = lines, keys = Input.Text.keys) }

/** Whole US dollars. */
@Composable
fun MoneyField(label: String, state: TextFieldState) = Labeled(label) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Muted("$", size = 16)
        Entry(state, label, Modifier.weight(1f), keys = KeyboardOptions(keyboardType = KeyboardType.Number), only = InputTransformation {
            if (length > 12 || !asCharSequence().all { it.isDigit() }) revertAllChanges()
        })
    }
}

/** A box that opens a list to choose one from. */
@Composable
fun <T> PickField(label: String, value: T, options: List<Pair<T, String>>, onPick: (T) -> Unit) {
    var open by remember { mutableStateOf(false) }
    val p = palette
    val text = options.firstOrNull { it.first == value }?.second ?: "Choose"
    Labeled(label) {
        val shape = RoundedCornerShape(12.dp)
        Row(
            Modifier.fillMaxWidth().clip(shape).background(p.card).border(1.dp, p.line, shape).clickable(role = Kind.DropdownList) { open = true }
                .defaultMinSize(minHeight = 50.dp).padding(horizontal = 14.dp).semantics(mergeDescendants = true) { contentDescription = label; stateDescription = text },
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(text, Modifier.weight(1f), if (options.any { it.first == value }) p.ink else p.muted)
            Icon(painterResource(R.drawable.down), null, tint = p.muted)
        }
    }
    if (open) PickList(label, value, options, { open = false }, onPick)
}

@Composable
fun <T> PickList(title: String, value: T, options: List<Pair<T, String>>, close: () -> Unit, onPick: (T) -> Unit) = Dialog(close) {
    val p = palette
    val at = options.indexOfFirst { it.first == value }
    Card(fill = p.bg) {
        Text(title, style = serif(24))
        LazyColumn(Modifier.heightIn(max = 480.dp), rememberLazyListState((at - 2).coerceAtLeast(0))) {
            items(options) { (v, text) ->
                Row(
                    Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).clickable(role = Kind.RadioButton) { onPick(v); close() }
                        .semantics { selected = v == value }.defaultMinSize(minHeight = 48.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(text, Modifier.weight(1f), style = ui(16, 500))
                    if (v == value) Icon(painterResource(R.drawable.check), null, Modifier.size(18.dp), p.brandText)
                }
            }
        }
    }
}

@Composable
fun CountryField(label: String, code: String, onPick: (String) -> Unit) {
    // A place typed on another screen stays selectable.
    val other = if (code.isNotEmpty() && Options.countries.none { it.first == code }) listOf(code to code.placeName) else emptyList()
    PickField(label, code, other + Options.countries, onPick)
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun Flow(gap: Int = 6, content: @Composable FlowRowScope.() -> Unit) =
    FlowRow(horizontalArrangement = Arrangement.spacedBy(gap.dp), verticalArrangement = Arrangement.spacedBy(gap.dp), content = content)

/** Chips to switch on and off. */
@Composable
fun Choices(label: String, options: List<String>, chosen: List<String>, one: Boolean = false, onChange: (List<String>) -> Unit) = Labeled(label) {
    // "fintech" and "Fintech" are one choice. Older choices that aren't in today's list can still be removed.
    fun same(a: String, b: String) = a.equals(b, ignoreCase = true)
    Flow(8) {
        (options + chosen.filter { c -> options.none { same(it, c) } }).forEach { o ->
            val on = chosen.any { same(it, o) }
            FilterPill(o.stageName, on) { onChange(if (on) chosen.filterNot { same(it, o) } else if (one) listOf(o) else chosen + o) }
        }
    }
}

/** Regions to switch on and off, and countries to add. */
@Composable
fun PlacesField(label: String, chosen: List<String>, onChange: (List<String>) -> Unit) = Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
    var adding by remember { mutableStateOf(false) }
    Choices(label, Options.regions, chosen, onChange = onChange)
    Pill("Add a country", primary = false) { adding = true }
    if (adding) PickList("Add a country", "", Options.countries.map { it.second to it.second }, { adding = false }) { if (it !in chosen) onChange(chosen + it) }
}

/** Countries to add, and to tap away again. Keeps codes. */
@Composable
fun CountriesField(label: String, codes: List<String>, onChange: (List<String>) -> Unit) = Labeled(label) {
    var adding by remember { mutableStateOf(false) }
    if (codes.isNotEmpty()) Flow(8) { codes.forEach { c -> FilterPill(c.placeName, true) { onChange(codes - c) } } }
    Pill("Add a country", primary = false) { adding = true }
    if (adding) PickList("Add a country", "", Options.countries, { adding = false }) { if (it !in codes) onChange(codes + it) }
}

@Composable
fun FilterPill(text: String, on: Boolean, menu: Boolean = false, onClick: () -> Unit) {
    val p = palette
    val color = if (on) Color.White else p.ink
    Row(
        Modifier.clip(CircleShape).background(if (on) p.brand else p.tint).clickable(role = Kind.Button, onClick = onClick).semantics { selected = on }
            .defaultMinSize(minHeight = 44.dp).padding(start = 14.dp, end = if (menu) 8.dp else 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(text, color = color, maxLines = 1, style = ui(14, 500))
        if (menu) Icon(painterResource(R.drawable.down), null, Modifier.size(18.dp), color)
    }
}

@Composable
fun SwitchRow(label: String, on: Boolean, enabled: Boolean = true, onChange: (Boolean) -> Unit) = Row(
    Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).toggleable(on, enabled = enabled, role = Kind.Switch, onValueChange = onChange).defaultMinSize(minHeight = 48.dp),
    Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
) {
    Text(label, Modifier.weight(1f), style = ui(15))
    Toggle(on)
}

@Composable
fun Toggle(on: Boolean, enabled: Boolean = true) =
    Switch(on, null, enabled = enabled, colors = SwitchDefaults.colors(Color.White, palette.brand, uncheckedThumbColor = palette.muted, uncheckedTrackColor = palette.tint, uncheckedBorderColor = palette.muted))

/** One to five stars. */
@Composable
fun Stars(label: String, value: Int, onChange: (Int) -> Unit) = Row(verticalAlignment = Alignment.CenterVertically) {
    Text(label, Modifier.weight(1f), style = ui(15, 500))
    for (i in 1..5) Box(
        Modifier.size(42.dp, 48.dp).clip(RoundedCornerShape(8.dp)).clickable(role = Kind.Button) { onChange(i) }
            .semantics(mergeDescendants = true) { contentDescription = "$label: $i star${if (i == 1) "" else "s"}"; selected = i == value },
        Alignment.Center,
    ) { Text("★", color = if (i <= value) palette.star else palette.muted.copy(alpha = 0.35f), style = ui(24)) }
}

/** A person being typed in. */
class PersonDraft(m: Member? = null) {
    val name = TextFieldState(m?.name.orEmpty()); val role = TextFieldState(m?.role.orEmpty()); val linkedin = TextFieldState(m?.linkedin.orEmpty())
    val member get() = name.typed.filled?.let { Member(it, role.typed, linkedin.typed) }
    override fun toString() = "$member"
}
val TextFieldState.typed get() = text.trim().toString()

@Composable
fun rememberText(value: String?) = rememberTextFieldState(value.orEmpty())

@Composable
fun TeamEditor(team: MutableList<PersonDraft>) {
    team.forEach { m ->
        key(m) {
            Card {
                Field("Full name", m.name); Field("Role", m.role); Field("LinkedIn", m.linkedin, "linkedin.com/in/…", Input.Web)
                Quiet("Remove", color = palette.danger) { team.remove(m) }
            }
        }
    }
    if (team.size < 20) Pill("Add a person", Modifier.fillMaxWidth(), primary = false) { team.add(PersonDraft()) }
}

@Composable
fun TeamRows(team: List<Member>) {
    val web = LocalUriHandler.current
    team.forEach { m ->
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
            Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                Text(m.name.orEmpty(), style = ui(15, 500))
                m.role.filled?.let { Muted(it, size = 13) }
            }
            m.linkedin.filled?.let { u -> Quiet("LinkedIn") { web.openUri(u.webUrl) } }
        }
    }
}

/** A label and its value; nothing when there's no value. */
@Composable
fun Fact(label: String, value: String?) {
    val text = value.filled ?: return
    Row(Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}, Arrangement.spacedBy(16.dp)) {
        Muted(label, size = 15); Text(text, Modifier.weight(1f), textAlign = TextAlign.End, style = ui(15, 500))
    }
}

/** The three dots (or `icon`) and what they offer. */
@Composable
fun MoreMenu(label: String, vararg items: Pair<String, () -> Unit>, danger: String? = null, icon: Int = R.drawable.more) {
    var open by remember { mutableStateOf(false) }
    Box {
        IconTap(icon, label) { open = true }
        Menu(open, { open = false }, items, danger)
    }
}

@Composable
fun Menu(open: Boolean, close: () -> Unit, items: Array<out Pair<String, () -> Unit>>, danger: String? = null) =
    DropdownMenu(open, close, containerColor = palette.card) {
        items.forEach { (text, go) -> DropdownMenuItem({ Text(text, color = if (text == danger) palette.danger else palette.ink, style = ui(15)) }, { close(); go() }) }
    }

@Composable
fun Confirm(title: String, text: String?, action: String, close: () -> Unit, go: () -> Unit) = Dialog(close) {
    Card(fill = palette.bg) {
        Text(title, style = serif(24))
        if (text != null) Muted(text, size = 15)
        Flow(8) { Pill(action) { close(); go() }; Pill("Cancel", primary = false, onClick = close) }
    }
}
