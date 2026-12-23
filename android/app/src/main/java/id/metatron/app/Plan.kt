package id.metatron.app

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import java.util.Locale
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.serialization.Serializable

private class PlanState {
    @Serializable
    class Status(
        /** The plan level, despite the name. */
        val subscriptionTier: String? = null,
        val subscriptionPeriodEnd: String? = null, val pendingDowngradeTo: String? = null, val cancelAtPeriodEnd: Boolean? = null,
    )
    @Serializable class Usage(val messagesToday: Int, val dailyLimit: Int? = null, val aiUsagePercent: Int? = null, val aiUsageRenews: String? = null)
    @Serializable class Invoice(val id: String, val amount: Double, val currency: String, val paymentMethod: String, val periodStart: String, val periodEnd: String, val createdAt: String)

    var status by mutableStateOf<Status?>(null)
    var usage by mutableStateOf<Usage?>(null)
    var invoices by mutableStateOf<List<Invoice>>(emptyList())

    suspend fun load(book: Book) = coroutineScope {
        // Usage and invoices may fail without hiding the plan.
        val u = async { try { book.api.get<Usage?>("/kevin/usage") } catch (_: ApiError) { null } }
        val i = async { try { book.api.get<List<Invoice>?>("/subscriptions/invoices") } catch (_: ApiError) { null } }
        status = book.request { book.api.get<Status?>("/subscriptions/status") } ?: Status()
        usage = u.await(); invoices = i.await().orEmpty()
    }
}

private fun features(me: Me): List<String> {
    if (me.kind == Role.Connector) return emptyList()
    val founder = me.kind == Role.Founder
    val who = if (founder) "investor" else "founder"
    if (!me.paid) return listOf("Kevin on WhatsApp, Telegram or your own AI", "Kevin on fast AI models") +
        (if (founder) listOf("Profile and pitch deck, read by Kevin", "Angel Score") else listOf("Browse founder profiles and decks")) + "1 $who match a week"
    return listOf(
        if (me.isPro) "Kevin on our most capable AI models" else "Kevin on stronger AI models", "Voice replies from Kevin",
        "${if (me.isPro) 10 else 3} $who matches a week", "Strong-match alerts", "${if (me.isPro) 50 else 20} search results with details",
        "Kevin fills in your profile from your ${if (founder) "deck, " else ""}website or LinkedIn",
    ) + if (founder) listOf("Full Angel Score breakdown") else emptyList()
}

/**
 * The plan someone has and how much of it is used. Nothing is sold here:
 * Google has its own rules for that.
 */
@Composable
fun PlanPage(me: Me, book: Book) {
    val here = LocalShown.current
    val s = kept { PlanState() }
    LaunchedEffect(Unit) { if (s.status == null) here.work.run { s.load(book) } }
    PageFrame("Plan", { book.nav.close(here) }) {
        val status = s.status ?: return@PageFrame Waiting(here.work.problem, Modifier.fillMaxWidth().padding(top = 60.dp)) { here.work.run { s.load(book) } }
        Card {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(me.plan, Modifier.weight(1f), style = serif(30))
                if (me.paid) Chip("Active", palette.good)
            }
            val end = status.subscriptionPeriodEnd.dayText
            if (me.paid && end != null) {
                val next = status.pendingDowngradeTo.filled
                Muted(if (next != null) "Changes to ${next.capital} on $end" else if (status.cancelAtPeriodEnd == true) "Cancelled. Ends $end" else "Active until $end", size = 16)
            }
            features(me).forEach {
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Icon(painterResource(R.drawable.check), null, Modifier.padding(top = 3.dp).size(16.dp), palette.brandText)
                    Text(it)
                }
            }
        }
        s.usage?.let { u ->
            Card {
                val percent = u.aiUsagePercent
                val limit = u.dailyLimit
                if (percent != null) {
                    Bar("Kevin this month", "$percent%", percent / 100f)
                    u.aiUsageRenews.filled?.let { Muted("Renews $it", size = 13) }
                } else if (limit != null) Bar("Messages to Kevin today", "${u.messagesToday} of $limit", u.messagesToday.toFloat() / limit.coerceAtLeast(1))
                else Fact("Messages to Kevin today", "${u.messagesToday}")
            }
        }
        if (s.invoices.isNotEmpty()) Card {
            Eyebrow("Invoices")
            s.invoices.forEachIndexed { n, i ->
                if (n > 0) HorizontalDivider(color = palette.line)
                Row(Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}, Arrangement.spacedBy(12.dp)) {
                    Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                        Text(i.createdAt.dayText.orEmpty(), style = ui(15, 500))
                        val from = i.periodStart.dayText
                        val to = i.periodEnd.dayText
                        if (from != null && to != null) Muted("$from – $to", size = 13)
                    }
                    Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text("${i.currency} ${String.format(Locale.UK, "%,.2f", i.amount)}", style = ui(15, 500))
                        Muted(i.paymentMethod.capital, size = 13)
                    }
                }
            }
        }
        if (me.paid) Muted("Billing is managed on the metatron website.", size = 13)
    }
}

@Composable
private fun Bar(label: String, value: String, share: Float) = Column(Modifier.semantics(mergeDescendants = true) {}, Arrangement.spacedBy(10.dp)) {
    Row { Text(label, Modifier.weight(1f), style = ui(15, 500)); Muted(value, size = 16) }
    Box(Modifier.fillMaxWidth().height(6.dp).background(palette.tint, CircleShape)) {
        Box(Modifier.fillMaxWidth(share.coerceIn(0.02f, 1f)).height(6.dp).background(palette.brand, CircleShape))
    }
}
