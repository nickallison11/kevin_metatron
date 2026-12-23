@file:UseSerializers(Dates::class)

package id.metatron.app

import android.net.Uri
import java.time.Instant
import java.util.UUID
import kotlinx.serialization.Serializable
import kotlinx.serialization.UseSerializers

// What the server sends.

/** One of Kevin's matches (GET /kevin-matches). */
@Serializable
data class Pick(
    val id: String, val score: Int, val reasoning: String? = null,
    val firmName: String? = null, val companyName: String? = null, val stage: String? = null, val sector: String? = null,
    val country: String? = null, val logoUrl: String? = null,
    val generatedAt: Instant, val firstMatchedAt: Instant? = null, val introRequestedAt: Instant? = null,
    val angelScore: Int? = null, val investorScore: Score? = null,
) {
    @Serializable data class Score(val score: Int)
    val name get() = firmName.filled ?: companyName.filled ?: "Match"
    val isNew get() = (firstMatchedAt ?: generatedAt) > daysAgo(7)
    val tags get() = listOfNotNull(sector.filled?.firstOfList, stage.filled?.firstOfList?.stageName, country.filled?.firstOfList?.placeName)
}

/** Someone asked to meet the user (GET /kevin-matches/received-intros). */
@Serializable
data class IntroRequest(
    val id: String, val score: Int,
    val firmName: String? = null, val companyName: String? = null, val oneLiner: String? = null, val stage: String? = null,
    val sector: String? = null, val country: String? = null, val logoUrl: String? = null, val angelScore: Int? = null,
    val introRequestedAt: Instant, val introAcceptedAt: Instant? = null, val introPassedAt: Instant? = null,
    val ownContact: Boolean,
) {
    val name get() = companyName.filled ?: firmName.filled
}

/** An intro the user asked for, or answered (GET /kevin-matches/deals). */
@Serializable
data class Deal(
    val id: String, val status: String, val requestedAt: Instant, val updatedAt: Instant,
    val name: String? = null, val logoUrl: String? = null, val outcome: String? = null, val outcomeReason: String? = null,
    val ownContact: Boolean, val goesOut: Instant? = null,
) {
    enum class Column { Requested, Connected, Closed }

    val column get() = when {
        status == "declined" || status == "passed" || outcome in closing -> Column.Closed
        status == "connected" -> Column.Connected
        else -> Column.Requested
    }

    /** other: "Investor" or "Founder". */
    fun note(other: String): String {
        if (goesOut != null) return "Goes out ${goesOut.longDay}"
        return when (column) {
            Column.Requested -> {
                // A message to someone outside metatron, unanswered for two weeks.
                val noReply = ownContact && requestedAt < daysAgo(14)
                (if (noReply) "No reply · requested " else "Requested ") + requestedAt.ago
            }
            Column.Connected -> open[outcome] ?: "Connected ${updatedAt.ago}"
            Column.Closed -> listOfNotNull(
                closing[outcome] ?: if (status == "declined") "$other declined" else "You passed", reasons[outcomeReason],
            ).joinToString(" · ")
        }
    }
}

// What the user told Kevin about an intro, and how each reads.
private val closing = mapOf("investing" to "Invested", "passed" to "Passed", "declined" to "Passed", "poor_match" to "Passed", "no_meeting" to "No meeting")
private val open = mapOf("met" to "Met", "good_match" to "Good fit", "follow_up" to "Following up", "not_met_yet" to "Not met yet")
private val reasons = mapOf(
    "too_early" to "too early", "too_late" to "too late", "sector" to "sector", "ticket_size" to "cheque size", "traction" to "traction",
    "team" to "team", "geography" to "geography", "not_now" to "not now",
)

/** The match card (GET /match-page/:id/me), the same one the website shows. */
@Serializable
data class MatchPage(
    val card: Card, val side: String, val status: String, val score: Int? = null, val ownContact: Boolean,
    val why: String? = null, val deckUrl: String? = null, val otherUserId: String? = null,
    val actions: List<String>, val contact: Contact? = null,
) {
    @Serializable
    data class Card(
        val kind: String, val name: String, val person: String? = null, val headline: String? = null, val location: String? = null,
        val logoUrl: String? = null, val website: String? = null, val linkedinUrl: String? = null,
        val personHeadline: String? = null, val personPhoto: String? = null,
        val tags: List<String>, val details: List<String>, val career: List<String>, val score: Int? = null, val facts: List<List<String>>,
    )
    @Serializable data class Contact(val email: String, val phone: String? = null)
}

/** The match in a link Kevin sends: /m/<id>, or a dashboard link with ?match=<id>. */
fun matchIn(url: String): String? {
    val u = Uri.parse(url)
    if (u.host != Uri.parse(BuildConfig.WEB).host && u.host != "kevin.metatron.id") return null
    val parts = u.pathSegments
    val id = if (parts.size == 2 && parts[0] == "m") parts[1] else if (u.isHierarchical) u.getQueryParameter("match") else null
    return id?.let { runCatching { UUID.fromString(it).toString() }.getOrNull() }
}

// The user's own profile, as the dashboard needs it.

@Serializable data class StartupProfile(val companyName: String? = null, val pitchDeckUrl: String? = null)
@Serializable data class Member(val name: String? = null, val role: String? = null, val linkedin: String? = null)

@Serializable
data class Pitch(
    val id: String, val description: String? = null, val problem: String? = null, val solution: String? = null, val marketSize: String? = null,
    val businessModel: String? = null, val traction: String? = null, val fundingAsk: String? = null, val incorporationCountry: String? = null,
    val useOfFunds: String? = null, val teamMembers: List<Member>? = null,
) {
    companion object {
        /** The website's pitch sections, in page order (lib/pitchSections.ts). */
        val sections: List<Pair<String, (Pitch) -> Boolean>> = listOf(
            "Overview" to { it.description.filled != null },
            "Problem & solution" to { it.problem.filled != null && it.solution.filled != null },
            "Market & model" to { it.marketSize.filled != null && it.businessModel.filled != null },
            "Traction" to { it.traction.filled != null },
            "The raise" to { it.fundingAsk.filled != null && it.incorporationCountry.filled != null },
            "Use of funds" to { it.useOfFunds.filled != null },
            "Team" to { p -> p.teamMembers.orEmpty().any { it.name.filled != null } },
        )
    }
}

@Serializable
data class InvestorProfile(
    val firmName: String? = null, val investmentThesis: String? = null, val bio: String? = null, val country: String? = null,
    val sectors: List<String>? = null, val stages: List<String>? = null, val ticketSizeMin: Long? = null, val ticketSizeMax: Long? = null,
) {
    val thesis get() = investmentThesis.filled ?: bio.filled
    val focused get() = !sectors.isNullOrEmpty() && !stages.isNullOrEmpty()
}

@Serializable data class LogoUrls(val logoUrl: String? = null, val iconUrl: String? = null)

@Serializable
data class AngelScore(
    val score: Int, val teamScore: Int? = null, val marketScore: Int? = null, val tractionScore: Int? = null, val pitchScore: Int? = null,
    val reasoning: String? = null, val upToDate: Boolean? = null,
) {
    val parts get() = listOf("Team" to teamScore, "Market" to marketScore, "Traction" to tractionScore, "Pitch" to pitchScore)
        .mapNotNull { (l, v) -> v?.let { l to it } }
}

@Serializable
data class CommunityScore(
    val ratingCount: Int, val communityScore: Double? = null, val avgTeamScore: Double? = null, val avgMarketScore: Double? = null,
    val avgTractionScore: Double? = null, val avgProductScore: Double? = null,
)

@Serializable
data class Review(
    val id: String, val tier: String, val overallStars: Int, val comment: String? = null, val reviewerName: String? = null,
    val reviewerEmail: String? = null, val reviewerRole: String? = null, val isFlagged: Boolean, val createdAt: Instant,
) {
    val kind get() = when {
        tier == "reviewer" -> "Reviewer"
        tier != "platform" -> "Guest"
        reviewerRole == "INVESTOR" -> "Investor"
        reviewerRole == "INTERMEDIARY" -> "Connector"
        else -> "Founder"
    }
}

@Serializable data class DeckView(val id: String, val viewedAt: Instant, val viewerOrg: String? = null, val viewerEmail: String? = null)

/** "Is this you?": a listed firm or startup at the account's domain. */
@Serializable data class Claim(val id: String, val name: String, val domain: String, val instant: Boolean)
