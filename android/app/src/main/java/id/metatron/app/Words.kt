package id.metatron.app

import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.temporal.ChronoUnit
import java.util.Locale

// Small text helpers, the same as the iPhone app's. The app is in English.

/** Null when empty or only spaces. */
val String?.filled get() = this?.trim()?.ifEmpty { null }

/** "Seed, Series A, Series B" -> "Seed +2"; "Technology (fintech, SaaS)" -> "Technology +1". */
val String.firstOfList: String
    get() {
        val all = split(",").map { it.trim() }.filter { it.isNotEmpty() }
        val first = all.firstOrNull()?.substringBefore("(")?.trim() ?: return this
        return if (all.size > 1) "$first +${all.size - 1}" else first
    }

/** "NG" -> "Nigeria"; anything longer is already a place name. */
val String.placeName get() = if (length == 2) Locale.Builder().runCatching { setRegion(this@placeName).build().getDisplayCountry(Locale.UK) }.getOrDefault("").ifEmpty { this } else this

val String.capital get() = replaceFirstChar { it.uppercase(Locale.UK) }

/** "pre-seed" -> "Pre-seed", "series-a" -> "Series A". */
val String.stageName: String
    get() = when {
        this != lowercase() -> this
        '_' in this -> replace('_', '-').stageName
        startsWith("pre-series-") -> "Pre-Series " + drop(11).uppercase()
        startsWith("series-") -> "Series " + drop(7).uppercase()
        else -> capital
    }

/** A web address as people type it: "acme.com" -> https://acme.com. */
val String.webUrl get() = if (startsWith("http", ignoreCase = true)) this else "https://$this"

val Double.oneDecimal get() = String.format(Locale.UK, "%.1f", this)

private val short = DateTimeFormatter.ofPattern("d MMM yyyy", Locale.UK)
private val long = DateTimeFormatter.ofPattern("EEEE d MMMM", Locale.UK)

val Instant.day: LocalDate get() = atZone(ZoneId.systemDefault()).toLocalDate()
val Instant.longDay: String get() = long.format(day)
val Instant.ago: String
    get() {
        val days = ChronoUnit.DAYS.between(day, LocalDate.now())
        return if (days <= 0) "today" else if (days == 1L) "yesterday" else if (days < 30) "$days days ago" else short.format(day)
    }
fun daysAgo(n: Long): Instant = Instant.now().minus(n, ChronoUnit.DAYS)

/** "2026-12-23 10:15:00+00" -> "23 Dec 2026". */
val String?.dayText get() = try { short.format(LocalDate.parse(orEmpty().take(10))) } catch (_: java.time.DateTimeException) { null }

/** "Fintech, Payments" -> ["Fintech", "Payments"]. */
val String?.parts get() = orEmpty().split(",").map { it.trim() }.filter { it.isNotEmpty() }

val String.sectorName get() = if (this != lowercase()) this else Options.sectors.firstOrNull { it.equals(this, ignoreCase = true) } ?: capital

/** $250k, $1.5M. */
fun money(n: Long) = when {
    n >= 1_000_000 -> if (n % 1_000_000 == 0L) "$${n / 1_000_000}M" else "$${(n / 1e6).oneDecimal}M"
    n >= 1000 -> "$${n / 1000}k"
    else -> "$$n"
}
fun chequeSize(min: Long?, max: Long?) = when {
    min != null && max != null -> if (min == max) money(min) else "${money(min)} – ${money(max)}"
    min != null -> "From ${money(min)}"
    max != null -> "Up to ${money(max)}"
    else -> null
}

/** Every word typed appears somewhere. */
fun String.foundIn(vararg texts: String?) = split(" ").filter { it.isNotBlank() }.all { w -> texts.any { it?.contains(w, ignoreCase = true) == true } }
