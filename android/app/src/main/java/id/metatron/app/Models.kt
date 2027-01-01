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
    val id: String, val matchedUserId: String? = null, val score: Int, val oneLiner: String? = null, val reasoning: String? = null,
    val firmName: String? = null, val companyName: String? = null, val stage: String? = null, val sector: String? = null,
    val country: String? = null, val logoUrl: String? = null,
    val generatedAt: Instant, val firstMatchedAt: Instant? = null, val introRequestedAt: Instant? = null,
    val introAcceptedAt: Instant? = null, val introPassedAt: Instant? = null,
    val angelScore: Int? = null, val investorScore: InvestorScore? = null, val criteria: Criteria? = null,
) {
    val name get() = firmName.filled ?: companyName.filled ?: "Match"
    val isNew get() = (firstMatchedAt ?: generatedAt) > daysAgo(7)
    val tags get() = listOfNotNull(sector.filled?.firstOfList, stage.filled?.firstOfList?.stageName, country.filled?.firstOfList?.placeName)
}

/** Someone asked to meet the user (GET /kevin-matches/received-intros). */
@Serializable
data class IntroRequest(
    val id: String, val forUserId: String, val score: Int,
    val firmName: String? = null, val companyName: String? = null, val oneLiner: String? = null, val stage: String? = null,
    val sector: String? = null, val country: String? = null, val logoUrl: String? = null, val angelScore: Int? = null,
    val introRequestedAt: Instant, val introAcceptedAt: Instant? = null, val introPassedAt: Instant? = null,
    val ownContact: Boolean, val criteria: Criteria? = null,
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
    /** The match's own ID: the page may have been opened by a short link. */
    val id: String? = null,
    val card: Card, val side: String, val status: String, val ownContact: Boolean,
    val criteria: Criteria? = null, val checks: Checks? = null,
    val why: String? = null, val deckUrl: String? = null, val otherUserId: String? = null,
    val actions: List<String>, val contact: Contact? = null,
) {
    @Serializable
    data class Card(
        val kind: String, val name: String, val person: String? = null, val headline: String? = null, val location: String? = null,
        val logoUrl: String? = null, val website: String? = null, val linkedinUrl: String? = null,
        val personHeadline: String? = null, val personPhoto: String? = null,
        val tags: List<String>, val details: List<String>, val career: List<String>, val facts: List<List<String>>,
    )
    @Serializable data class Contact(val email: String, val phone: String? = null)
}

/** The match in a link Kevin sends: /m/<code>, /m/<id>, or a dashboard link with ?match=<id>. */
fun matchIn(url: String): String? {
    val u = Uri.parse(url)
    if (u.host != Uri.parse(BuildConfig.WEB).host && u.host != "kevin.metatron.id") return null
    val parts = u.pathSegments
    val short = parts.size == 2 && parts[0] == "m"
    if (short && Regex("[A-Za-z0-9]{12}").matches(parts[1])) return parts[1]
    val id = if (short) parts[1] else if (u.isHierarchical) u.getQueryParameter("match") else null
    return id?.let { runCatching { UUID.fromString(it).toString() }.getOrNull() }
}

// The user's own profile, as the dashboard needs it.

@Serializable
data class StartupProfile(
    val companyName: String? = null, val legalName: String? = null, val oneLiner: String? = null, val stage: String? = null, val sector: String? = null,
    val country: String? = null, val website: String? = null, val pitchDeckUrl: String? = null, val deckPublic: Boolean? = null,
)
@Serializable data class Member(val name: String? = null, val role: String? = null, val linkedin: String? = null)

@Serializable
data class Pitch(
    val id: String, val description: String? = null, val problem: String? = null, val solution: String? = null, val marketSize: String? = null,
    val businessModel: String? = null, val traction: String? = null, val fundingAsk: String? = null, val incorporationCountry: String? = null,
    val useOfFunds: String? = null, val whyNow: String? = null, val progress: String? = null, val competitors: String? = null,
    val teamBackground: String? = null, val teamMembers: List<Member>? = null,
) {
    /** One text of the pitch. `key` is the server's name for it. */
    class Text(val label: String, val key: String, val short: Boolean = false, val get: (Pitch) -> String?)
    class Section(val key: String, val label: String, vararg val texts: Text) {
        fun done(p: Pitch) = (key != "team" || p.team.isNotEmpty()) && texts.all { it.get(p).filled != null }
    }
    val team get() = teamMembers.orEmpty().filter { it.name.filled != null }

    companion object {
        /** The website's pitch sections, in page order (lib/pitchSections.ts). */
        val sections = listOf(
            Section("overview", "Overview", Text("What does the company do?", "description") { it.description }),
            Section("problem", "Problem & solution", Text("The problem", "problem") { it.problem }, Text("Our solution", "solution") { it.solution },
                Text("Competitors, and what makes you different", "competitors") { it.competitors }),
            Section("market", "Market & model", Text("Market size", "market_size") { it.marketSize }, Text("Why now?", "why_now") { it.whyNow },
                Text("Business model", "business_model") { it.businessModel }),
            Section("traction", "Traction", Text("What have you achieved so far?", "traction") { it.traction },
                Text("What got done in the last 3 months?", "progress") { it.progress }),
            Section("raise", "The raise", Text("Raising", "funding_ask", true) { it.fundingAsk }, Text("Incorporated in", "incorporation_country", true) { it.incorporationCountry }),
            Section("funds", "Use of funds", Text("Where will the money go?", "use_of_funds") { it.useOfFunds }),
            Section("team", "Team", Text("What did the founders do before this?", "team_background") { it.teamBackground }),
        )
    }
}

@Serializable
data class InvestorProfile(
    val firmName: String? = null, val investmentThesis: String? = null, val bio: String? = null, val country: String? = null,
    val sectors: List<String>? = null, val stages: List<String>? = null,
    /** Where they invest: regions and countries by name. */
    val geographies: List<String>? = null,
    /** Every country they are based in, as codes; `country` is the first. */
    val countries: List<String>? = null, val ticketSizeMin: Long? = null, val ticketSizeMax: Long? = null,
    val website: String? = null, val linkedinUrl: String? = null, val passMessageTemplate: String? = null, val isAccredited: Boolean? = null,
    val teamMembers: List<Member>? = null,
    /** Worked out by the server. */
    val investorScore: InvestorScore? = null,
) {
    val thesis get() = investmentThesis.filled ?: bio.filled
    val focused get() = !sectors.isNullOrEmpty() && !stages.isNullOrEmpty()
}

@Serializable
data class InvestorScore(val score: Int, val parts: List<Part>? = null) {
    @Serializable data class Part(val id: String, val label: String, val points: Int, val done: Boolean)
}

/** The founder's links, deck cover and score (GET /founder-extras). */
@Serializable
data class FounderExtras(
    val founderName: String? = null, val founderLinkedin: String? = null, val companyLinkedin: String? = null, val companyX: String? = null,
    val companyGithub: String? = null, val deckCoverUrl: String? = null, val missing: List<Boost>, val deckPages: Int? = null,
    val angelScore: Int? = null, val deckUploadedAt: Instant? = null,
) {
    @Serializable data class Boost(val id: String, val points: Int)
    fun value(id: String) = when (id) {
        "name" -> founderName; "linkedin" -> founderLinkedin; "company_linkedin" -> companyLinkedin; "x" -> companyX; else -> companyGithub
    }.filled
}

/** An investor who wants to see a hidden deck. */
@Serializable data class DeckRequest(val id: String, val status: String, val message: String? = null, val name: String? = null, val firm: String? = null)

@Serializable data class LogoUrls(val logoUrl: String? = null, val iconUrl: String? = null)

@Serializable
data class AngelScore(
    val score: Int, val teamScore: Int? = null, val marketScore: Int? = null, val tractionScore: Int? = null, val pitchScore: Int? = null,
    val reasoning: String? = null, val upToDate: Boolean? = null,
) {
    val parts get() = listOf("Team" to teamScore, "Market" to marketScore, "Traction" to tractionScore, "Pitch" to pitchScore)
        .mapNotNull { (l, v) -> v?.let { l to it } }
}

/** The 15-question score (GET /angel-score/rating). No score with too few answers. */
@Serializable
data class AngelRating(val score: Int? = null, val answered: Int, val needed: Int, val questions: Int, val areas: List<Area>, val missing: List<Gap>) {
    @Serializable data class Area(val label: String, val points: Int, val of: Int)
    @Serializable data class Gap(val label: String, val section: String)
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
