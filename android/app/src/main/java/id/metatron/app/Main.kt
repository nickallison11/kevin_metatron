package id.metatron.app

import android.content.Context
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.browser.customtabs.CustomTabsIntent
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role as Kind
import androidx.compose.ui.unit.dp

enum class Tab(val label: String, val icon: Int) { Kevin("Kevin", R.drawable.chat), Dashboard("Dashboard", R.drawable.grid) }

private val LocalAccount = staticCompositionLocalOf<() -> Unit> { {} }

@Composable
fun Main(who: Session.Phase.SignedIn, session: Session) {
    val p = palette
    val book = who.book
    val tabs = if (book.role == Role.Connector) listOf(Tab.Kevin) else Tab.entries
    var tab by rememberSaveable { mutableStateOf(Tab.Kevin) }
    var account by rememberSaveable { mutableStateOf(false) }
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
    CompositionLocalProvider(LocalUriHandler provides links, LocalAccount provides { account = true }) {
        Scaffold(containerColor = p.bg, contentColor = p.ink, bottomBar = {
            if (tabs.size > 1) Column {
                HorizontalDivider(color = p.line)
                NavigationBar(containerColor = p.bg) {
                    tabs.forEach { t ->
                        NavigationBarItem(
                            tab == t, { tab = t }, { Icon(painterResource(t.icon), null) }, label = { Text(t.label, style = ui(12, 500)) },
                            colors = NavigationBarItemDefaults.colors(p.brandText, p.brandText, p.tint, p.muted, p.muted),
                        )
                    }
                }
            }
        }) { inner ->
            // The top is left to each screen; only the bar's height is taken here.
            Box(Modifier.padding(bottom = inner.calculateBottomPadding()).consumeWindowInsets(inner.onlyBottom())) {
                // Back goes to Kevin first, as in other Android apps with tabs.
                BackHandler(tab != Tab.Kevin) { tab = Tab.Kevin }
                kept.SaveableStateProvider(tab) {
                    when (tab) {
                        Tab.Kevin -> KevinScreen(who.me, who.chat)
                        Tab.Dashboard -> DashboardScreen(who.me, book, session)
                    }
                }
            }
        }
        book.opened?.let { MatchSheet(it, book) { book.opened = null } }
        if (account) AccountSheet(who.me, { account = false }, session)
    }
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

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AccountSheet(me: Me, close: () -> Unit, session: Session) {
    val p = palette
    ModalBottomSheet(close, containerColor = p.bg, contentColor = p.ink) {
        Column(Modifier.padding(horizontal = 18.dp).padding(bottom = 18.dp).navigationBarsPadding(), Arrangement.spacedBy(6.dp)) {
            Text(me.name, style = serif(30))
            if (me.name != me.email) Text(me.email, color = p.muted)
            Text("${me.plan} plan", color = p.muted)
            Pill("Sign out", Modifier.fillMaxWidth().padding(top = 14.dp), primary = false) { close(); session.signOut() }
        }
    }
}

