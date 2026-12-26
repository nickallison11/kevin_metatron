package id.metatron.app

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import java.util.UUID
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

enum class Tab(val icon: Int) { Kevin(R.drawable.chat), Dashboard(R.drawable.grid), Browse(R.drawable.search), Network(R.drawable.people), Profile(R.drawable.building) }

/** A page over the tabs. */
sealed interface Page {
    data object Matches : Page
    data class Edit(val part: Part) : Page
    data class Startup(val id: String) : Page
    data class Investor(val id: String) : Page
    data class RateStartup(val id: String, val mine: MyStartupReview) : Page
    data class RateInvestor(val id: String, val detail: InvestorDetail) : Page
    data class Person(val id: String) : Page
    /** Null: someone new. */
    data class EditPerson(val id: String?) : Page
    data class ReachOut(val id: String) : Page
    data object Account : Page
    data object Plan : Page
    data object KevinOn : Page
    data object Security : Page
    data class TwoFactor(val job: TwoFactorJob) : Page
    data object Notifications : Page
    data object Sharing : Page
    data object Listing : Page
    data object DeleteAccount : Page
    data object EditName : Page
    data object EditEmail : Page
    data object EditPassword : Page
}

/** The parts of a profile that are edited on their own page. */
sealed interface Part {
    data object Company : Part
    data class PitchSection(val key: String) : Part
    data class Link(val id: String) : Part
    data object Firm : Part
    data object Focus : Part
    data object Thesis : Part
    data object About : Part
    data object PassMessage : Part
    data object FirmTeam : Part
}

/** Something running that ends well or with a problem to show. It goes on when the phone is turned. */
class Work(private val scope: CoroutineScope) {
    /** What is going on, or null. */
    var busy by mutableStateOf<String?>(null); private set
    var problem by mutableStateOf<String?>(null)

    fun run(label: String = "", work: suspend () -> Unit) {
        if (busy != null) return
        busy = label; problem = null
        scope.launch {
            try { work() } catch (e: ApiError) { problem = e.message } finally { busy = null }
        }
    }

    /** The same without showing that something is going on. */
    fun quietly(work: suspend () -> Unit) {
        problem = null
        scope.launch { try { work() } catch (e: ApiError) { problem = e.message } }
    }
}

/** Which screen is showing, starting on [home]. Lives as long as the sign-in. */
class Nav(private val scope: CoroutineScope, val home: Tab) {
    class Shown(val page: Page, scope: CoroutineScope) {
        val id = UUID.randomUUID().toString()
        val work = Work(scope)
        /** What the page loaded, kept while another page is on top. */
        var data by mutableStateOf<Any?>(null)
    }

    var tab by mutableStateOf(home)
    val pages = mutableStateListOf<Shown>()
    /** The start of a message to Kevin, to finish in the chat. */
    var draft by mutableStateOf<String?>(null)

    fun open(page: Page) {
        // A double tap opens one page.
        if (pages.lastOrNull()?.page != page) pages.add(Shown(page, scope))
    }
    fun close(shown: Shown) { pages.remove(shown) }
    fun edit(part: Part) { profile(); open(Page.Edit(part)) }
    fun write(text: String) { pages.clear(); draft = text; tab = Tab.Kevin }
    fun profile() { pages.clear(); tab = Tab.Profile }
}

val LocalShown = staticCompositionLocalOf<Nav.Shown> { error("Not on a page") }
