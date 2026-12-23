package id.metatron.app

import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicSecureTextField
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.KeyboardActionHandler
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role as Kind
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Composable
fun Logo(height: Dp) = Image(painterResource(R.drawable.logo), "metatron", Modifier.height(height))

@Composable
fun Eyebrow(text: String, modifier: Modifier = Modifier) =
    Text(text.uppercase(), modifier, color = palette.muted, style = mono(11).copy(letterSpacing = 1.4.sp))

@Composable
fun Pill(text: String, modifier: Modifier = Modifier, primary: Boolean = true, enabled: Boolean = true, busy: Boolean = false, onClick: () -> Unit) {
    val p = palette
    Box(
        modifier.alpha(if (enabled || busy) 1f else 0.5f).clip(CircleShape).background(if (primary) p.brand else p.tint)
            .clickable(enabled && !busy, role = Kind.Button, onClick = onClick).defaultMinSize(minHeight = 48.dp).padding(horizontal = 18.dp),
        Alignment.Center,
    ) {
        if (busy) Spinner(if (primary) Color.White else p.ink) else Text(text, color = if (primary) Color.White else p.ink, maxLines = 1, style = ui(15, 600))
    }
}

/** A text button with a full-size touch area. */
@Composable
fun Quiet(text: String, modifier: Modifier = Modifier, color: Color = palette.brandText, onClick: () -> Unit) {
    Box(modifier.clip(RoundedCornerShape(8.dp)).clickable(role = Kind.Button, onClick = onClick).defaultMinSize(minHeight = 48.dp).padding(horizontal = 4.dp), Alignment.Center) {
        Text(text, color = color, style = ui(15, 500))
    }
}

@Composable
fun Spinner(color: Color = palette.muted) = CircularProgressIndicator(Modifier.size(22.dp), color = color, strokeWidth = 2.dp)

/** A text field in a box. The label is read out by TalkBack. */
@Composable
fun Entry(
    state: TextFieldState,
    label: String,
    modifier: Modifier = Modifier,
    hint: String = "",
    maxLines: Int = 1,
    keys: KeyboardOptions = KeyboardOptions.Default,
    onKey: KeyboardActionHandler? = null,
) = BasicTextField(
    state, modifier.semantics { contentDescription = label },
    textStyle = ui(16).copy(color = palette.ink), cursorBrush = SolidColor(palette.brandText), keyboardOptions = keys, onKeyboardAction = onKey,
    lineLimits = if (maxLines == 1) TextFieldLineLimits.SingleLine else TextFieldLineLimits.MultiLine(maxHeightInLines = maxLines),
    decorator = { FieldBox(if (state.text.isEmpty()) hint else "", it) },
)

@Composable
fun PasswordEntry(state: TextFieldState, label: String, modifier: Modifier = Modifier, ime: ImeAction = ImeAction.Go, onKey: KeyboardActionHandler? = null) =
    BasicSecureTextField(
        state, modifier.semantics { contentDescription = label },
        textStyle = ui(16).copy(color = palette.ink), cursorBrush = SolidColor(palette.brandText),
        keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Password, imeAction = ime), onKeyboardAction = onKey,
        decorator = { FieldBox("", it) },
    )

@Composable
private fun FieldBox(hint: String, field: @Composable () -> Unit) {
    val p = palette
    val shape = RoundedCornerShape(12.dp)
    Box(
        Modifier.fillMaxWidth().background(p.card, shape).border(1.dp, p.line, shape)
            .defaultMinSize(minHeight = 50.dp).padding(horizontal = 14.dp, vertical = 13.dp),
        Alignment.CenterStart,
    ) {
        if (hint.isNotEmpty()) Text(hint, Modifier.clearAndSetSemantics {}, color = p.muted)
        field()
    }
}

/** metatron's loading state: the logo, "Loading" and a thin sliding line. */
@Composable
fun Loader(label: String = "Loading") {
    val p = palette
    val at by rememberInfiniteTransition(label = "loader").animateFloat(-1 / 3f, 1f, infiniteRepeatable(tween(1300, easing = LinearEasing)), label = "line")
    Row(Modifier.clearAndSetSemantics { contentDescription = label }, Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Logo(30.dp)
        Column(verticalArrangement = Arrangement.spacedBy(7.dp)) {
            Text(label.uppercase(), color = p.muted, style = mono(11).copy(letterSpacing = 3.sp))
            Box(
                Modifier.width(86.dp).height(1.dp).background(p.tint).drawBehind {
                    val from = (at * size.width).coerceAtLeast(0f)
                    val to = ((at + 1 / 3f) * size.width).coerceAtMost(size.width)
                    drawRect(p.brand, Offset(from, 0f), Size(to - from, size.height))
                }
            )
        }
    }
}
