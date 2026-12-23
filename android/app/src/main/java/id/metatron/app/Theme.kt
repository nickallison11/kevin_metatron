package id.metatron.app

import android.app.UiModeManager
import android.os.Build
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.LocalActivity
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.text.selection.LocalTextSelectionColors
import androidx.compose.foundation.text.selection.TextSelectionColors
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.ExperimentalTextApi
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp

/** Colours from the web app's globals.css. */
class Palette(
    val bg: Color, val card: Color, val ink: Color, val muted: Color, val brand: Color, val brandText: Color,
    val line: Color, val feature: Color, val steel: Color, val good: Color, val star: Color, val danger: Color, val tint: Color,
)

private val Dark = Palette(
    bg = Color(0xff0d0e12), card = Color(0xff15171c), ink = Color(0xffedebe6), muted = Color(0xff9c9aa5),
    brand = Color(0xff6c5ce7), brandText = Color(0xffa99ff5), line = Color(0xff24272e), feature = Color(0xff232e38),
    steel = Color(0xff7fa6c9), good = Color(0xff7ee2a8), star = Color(0xfff6d38a), danger = Color(0xfff0a0a0),
    tint = Color.White.copy(alpha = 0.07f),
)
private val Light = Palette(
    bg = Color(0xfff6f4ef), card = Color(0xffffffff), ink = Color(0xff15151a), muted = Color(0xff66656e),
    brand = Color(0xff5a4ad4), brandText = Color(0xff4b3cc4), line = Color(0xffe3dfd6), feature = Color(0xffe4ecf2),
    steel = Color(0xff3e6c94), good = Color(0xff0f766e), star = Color(0xffb07412), danger = Color(0xffc0392b),
    tint = Color.Black.copy(alpha = 0.07f),
)
private val LocalPalette = staticCompositionLocalOf { Dark }
val palette @Composable get() = LocalPalette.current

@OptIn(ExperimentalTextApi::class)
private fun variable(file: Int, vararg weights: Int) = FontFamily(weights.map {
    Font(file, FontWeight(it), variationSettings = FontVariation.Settings(FontVariation.weight(it)))
})
private val Geist = variable(R.font.geist, 400, 500, 600)
private val GeistMono = variable(R.font.geist_mono, 400)
private val InstrumentSerif = FontFamily(Font(R.font.instrument_serif), Font(R.font.instrument_serif_italic, style = FontStyle.Italic))

fun ui(size: Int, weight: Int = 400) = TextStyle(fontFamily = Geist, fontSize = size.sp, fontWeight = FontWeight(weight), lineHeight = 1.35.em)
fun serif(size: Int) = TextStyle(fontFamily = InstrumentSerif, fontSize = size.sp, lineHeight = 1.1.em)
fun mono(size: Int) = TextStyle(fontFamily = GeistMono, fontSize = size.sp)
/** Small capitals above a card's title. */
val eyebrow = mono(11).copy(letterSpacing = 1.4.sp)

@Composable
fun MetatronTheme(theme: String, content: @Composable () -> Unit) {
    val dark = if (theme == "System") isSystemInDarkTheme() else theme == "Dark"
    val activity = LocalActivity.current as? ComponentActivity
    // The clock and battery stay readable, and from Android 12 the start screen follows too.
    LaunchedEffect(dark) { activity?.enableEdgeToEdge(SystemBarStyle.auto(0, 0) { dark }, SystemBarStyle.auto(0, 0) { dark }) }
    LaunchedEffect(theme) {
        if (Build.VERSION.SDK_INT >= 31) activity?.getSystemService(UiModeManager::class.java)?.setApplicationNightMode(
            when (theme) { "Light" -> UiModeManager.MODE_NIGHT_NO; "Dark" -> UiModeManager.MODE_NIGHT_YES; else -> UiModeManager.MODE_NIGHT_AUTO }
        )
    }
    val p = if (dark) Dark else Light
    // For the Material pieces we use (sheets, menus, spinners).
    val scheme = (if (dark) darkColorScheme() else lightColorScheme()).copy(
        primary = p.brand, onPrimary = Color.White, background = p.bg, onBackground = p.ink, surface = p.bg, onSurface = p.ink,
        surfaceContainerLow = p.bg, surfaceContainer = p.card, surfaceContainerHigh = p.card, onSurfaceVariant = p.muted,
        outline = p.line, outlineVariant = p.line, error = p.danger,
    )
    MaterialTheme(colorScheme = scheme) {
        CompositionLocalProvider(
            LocalPalette provides p,
            LocalContentColor provides p.ink,
            LocalTextStyle provides ui(16),
            LocalTextSelectionColors provides TextSelectionColors(p.brand, p.brand.copy(alpha = 0.35f)),
            content = content,
        )
    }
}
