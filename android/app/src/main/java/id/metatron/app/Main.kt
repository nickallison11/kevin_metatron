package id.metatron.app

import android.content.Context
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.browser.customtabs.CustomTabsIntent
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role as Kind
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

private val LocalAccount = staticCompositionLocalOf<() -> Unit> { {} }

@Composable
fun Main(who: Session.Phase.SignedIn, session: Session) {
    val p = palette
    val book = who.book
    val tabs = if (book.role == Role.Connector) listOf(Tab.Kevin) else Tab.entries
    val nav = book.nav
    val kept = rememberSaveableStateHolder()
    val system = LocalUriHandler.current
    val links = remember(system, book) {
        object : UriHandler {
            override fun openUri(uri: String) {
                // Match links from Kevin open the match here, not in the browser.
                val match = matchIn(uri)
                if (match != null && book.role != Role.Connector) book.opened = match
                // No app for it on this phone (an email link without a mail app).
                else try { system.openUri(uri) } catch (_: IllegalArgumentException) {}
            }
        }
    }
    WhileShown(who.me.id) { session.push.check(who.me) }
    LaunchedEffect(session.opened) {
        val o = session.opened ?: return@LaunchedEffect
        session.opened = null
        if (o.user != who.me.id) return@LaunchedEffect
        nav.pages.clear()
        nav.tab = Tab.Kevin
        book.opened = o.match.takeIf { book.role != Role.Connector }
        who.chat.reload()
    }
    // What was typed on a page is forgotten once it closes.
    val known = remember { mutableSetOf<String>() }
    val open = nav.pages.map { it.id }
    LaunchedEffect(open) { (known - open.toSet()).forEach(kept::removeState); known.clear(); known.addAll(open) }
    CompositionLocalProvider(LocalUriHandler provides links, LocalAccount provides { nav.open(Page.Account) }) {
        val shown = nav.pages.lastOrNull()
        if (shown != null) kept.SaveableStateProvider(shown.id) {
            CompositionLocalProvider(LocalShown provides shown) { PageContent(shown.page, who.me, book, session) }
        } else Scaffold(containerColor = p.bg, contentColor = p.ink, bottomBar = {
            if (tabs.size > 1) Column {
                HorizontalDivider(color = p.line)
                BoxWithConstraints {
                    val style = tabStyle(tabs.map { it.label(book) }, maxWidth)
                    NavigationBar(containerColor = p.bg) {
                        tabs.forEach { t ->
                            NavigationBarItem(
                                nav.tab == t, { nav.tab = t }, { Icon(painterResource(t.icon), null) },
                                label = { Text(t.label(book), maxLines = 1, overflow = TextOverflow.Ellipsis, style = style) },
                                colors = NavigationBarItemDefaults.colors(p.brandText, p.brandText, p.tint, p.muted, p.muted),
                            )
                        }
                    }
                }
            }
        }) { inner ->
            // The top is left to each screen; only the bar's height is taken here.
            Box(Modifier.padding(bottom = inner.calculateBottomPadding()).consumeWindowInsets(inner.onlyBottom())) {
                // Back goes to the first screen first, as in other Android apps with tabs.
                BackHandler(nav.tab != nav.home) { nav.tab = nav.home }
                kept.SaveableStateProvider(nav.tab) {
                    when (nav.tab) {
                        Tab.Kevin -> KevinScreen(who.me, who.chat, nav)
                        Tab.Dashboard -> DashboardScreen(who.me, book, session)
                        Tab.Browse -> BrowseScreen(who.me, book)
                        Tab.Network -> NetworkScreen(book)
                        Tab.Profile -> ProfileScreen(who.me, book)
                    }
                }
            }
        }
        book.opened?.let { MatchSheet(it, book) { book.opened = null } }
    }
}

/** The tab names' one size: 12, or smaller so the longest fits a narrow screen or large text. */
@Composable
private fun tabStyle(names: List<String>, bar: Dp): TextStyle {
    val normal = ui(12, 500)
    val measurer = rememberTextMeasurer()
    // The bar leaves 8 dp between tabs; 1 dp each is kept free for rounding.
    val room = with(LocalDensity.current) { ((bar - 8.dp * (names.size - 1)) / names.size - 1.dp).toPx() }
    val longest = names.maxOf { measurer.measure(it, normal, maxLines = 1).size.width }
    return if (longest <= room) normal else normal.copy(fontSize = normal.fontSize * (room / longest))
}

private fun Tab.label(book: Book) = if (this == Tab.Network) if (book.founder) "My Investors" else "My Founders" else name

@Composable
private fun PageContent(page: Page, me: Me, book: Book, session: Session) = when (page) {
    Page.Matches -> MatchesScreen(book)
    is Page.Edit -> PartEditor(page.part, me, book)
    is Page.Startup -> StartupPage(page.id, book)
    is Page.Investor -> InvestorPage(page.id, book)
    is Page.RateStartup -> StartupReviewEditor(page.id, page.mine, book)
    is Page.RateInvestor -> InvestorReviewEditor(page.id, page.detail, book)
    is Page.Person -> PersonPage(page.id, book)
    is Page.EditPerson -> PersonEditor(page.id, book)
    is Page.ReachOut -> ReachOutPage(page.id, book)
    Page.Account -> AccountPage(me, book, session)
    Page.Plan -> PlanPage(me, book)
    Page.KevinOn -> KevinOnPage(me, book, session)
    Page.Security -> SecurityPage(me, book, session)
    is Page.TwoFactor -> TwoFactorPage(page.job, me, book, session)
    Page.Notifications -> NotificationsPage(me, book, session)
    Page.Sharing -> SharingPage(me, book)
    Page.Listing -> ListingPage(book)
    Page.DeleteAccount -> DeleteAccountPage(me, book, session)
    Page.EditName -> NameEditor(me, book, session)
    Page.EditEmail -> EmailEditor(book, session)
    Page.EditPassword -> PasswordEditor(book)
}

/** A tab's screen: the bar, and content that pulls down to load again. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TabFrame(reload: suspend () -> Unit, content: @Composable () -> Unit) {
    val scope = rememberCoroutineScope()
    var pulling by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxSize().background(palette.bg).safeDrawingPadding(), horizontalAlignment = Alignment.CenterHorizontally) {
        TopBar()
        PullToRefreshBox(pulling, { pulling = true; scope.launch { try { reload() } finally { pulling = false } } }, Modifier.weight(1f).widthIn(max = 720.dp).fillMaxWidth()) { content() }
    }
}

/** Loading, or what went wrong with a way to try again. */
@Composable
fun Waiting(problem: String?, modifier: Modifier = Modifier.fillMaxSize(), retry: suspend () -> Unit) {
    val scope = rememberCoroutineScope()
    Box(modifier, Alignment.Center) { if (problem != null) Problem(problem) { scope.launch { retry() } } else Loader() }
}

private fun androidx.compose.foundation.layout.PaddingValues.onlyBottom() =
    androidx.compose.foundation.layout.PaddingValues(bottom = calculateBottomPadding())

/** Logo and account button on the main screens. */
@Composable
fun TopBar() = Box(Modifier.fillMaxWidth().padding(horizontal = 6.dp, vertical = 4.dp), Alignment.Center) {
    Logo(30.dp)
    IconTap(R.drawable.account, "Account", Modifier.align(Alignment.CenterEnd), LocalAccount.current)
}

@Composable
fun IconTap(icon: Int, label: String, modifier: Modifier = Modifier, onClick: () -> Unit) =
    Box(modifier.size(48.dp).clip(CircleShape).clickable(role = Kind.Button, onClick = onClick), Alignment.Center) {
        Icon(painterResource(icon), label, tint = palette.brandText)
    }

/** A web page inside the app (pitch decks, and pages the app doesn't have yet). */
fun Context.showPage(url: String) = try {
    CustomTabsIntent.Builder().build().launchUrl(this, Uri.parse(url))
} catch (_: android.content.ActivityNotFoundException) {}
