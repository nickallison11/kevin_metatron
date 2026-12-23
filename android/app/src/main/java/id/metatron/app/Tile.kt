package id.metatron.app

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import java.io.IOException
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import okhttp3.OkHttpClient
import okhttp3.Request

/** Logos and photos, kept in memory while the app runs. */
private object Logos {
    class Logo(val image: Bitmap, val light: Boolean)

    private const val LARGEST = 8L * 1024 * 1024
    private val http = OkHttpClient.Builder().callTimeout(30, TimeUnit.SECONDS).build()
    private val scope = CoroutineScope(Dispatchers.Main)
    private val known = LruCache<String, Logo>(200)
    private val loading = HashMap<String, Deferred<Logo?>>()

    fun cached(url: String): Logo? = known[url]

    /** Goes on when the tile scrolls away, so it's there when it comes back. */
    suspend fun load(url: String, side: Int = 240): Logo? = known[url] ?: loading.getOrPut(url) {
        scope.async {
            val logo = async(Dispatchers.IO) { fetch(url, side) }.await()
            loading.remove(url)
            logo?.also { known.put(url, it) }
        }
    }.await()

    private fun fetch(url: String, side: Int): Logo? {
        val bytes = try {
            http.newCall(Request.Builder().url(url).build()).execute().use { r ->
                if (!r.isSuccessful || r.body.contentLength() > LARGEST) return null
                val source = r.body.source()
                source.request(LARGEST + 1)
                if (source.buffer.size > LARGEST) return null
                source.buffer.readByteArray()
            }
        } catch (_: IOException) { return null } catch (_: IllegalArgumentException) { return null }
        // Tiles are at most 64 dp: keep a small copy.
        val o = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, o)
        val longest = maxOf(o.outWidth, o.outHeight)
        if (longest <= 0) return null
        o.inJustDecodeBounds = false
        o.inSampleSize = (longest / side).coerceAtLeast(1).takeHighestOneBit()
        val image = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, o) ?: return null
        return Logo(image, isLight(image))
    }

    /** A see-through logo drawn in light colours, which needs a dark backing. */
    private fun isLight(image: Bitmap): Boolean {
        val n = 48
        val px = IntArray(n * n)
        Bitmap.createScaledBitmap(image, n, n, true).getPixels(px, 0, n, 0, 0, n, n)
        var clear = 0; var seen = 0; var sum = 0.0
        for (c in px) {
            val a = c ushr 24
            if (a < 200) clear++
            if (a > 40) { seen++; sum += (0.2126 * (c shr 16 and 255) + 0.7152 * (c shr 8 and 255) + 0.0722 * (c and 255)) / 255 }
        }
        return clear > 0.08 * n * n && seen > 0 && sum / seen > 0.7
    }
}

/** A company's logo or a person's photo; the first letter until it loads, or when there's none. */
@Composable
fun Tile(name: String, url: String?, size: Dp = 44.dp, fill: Color = palette.feature) {
    val address = url.filled
    var logo by remember(address) { mutableStateOf(address?.let(Logos::cached)) }
    LaunchedEffect(address) { if (address != null && logo == null) logo = Logos.load(address) }
    val shape = RoundedCornerShape(size * 0.26f)
    val shown = logo
    Box(Modifier.size(size).clip(shape).clearAndSetSemantics {}, Alignment.Center) {
        if (shown != null) Image(
            remember(shown) { shown.image.asImageBitmap() }, null,
            Modifier.size(size).background(if (shown.light) Color(0xff141414) else Color.White).border(1.dp, palette.line, shape), contentScale = ContentScale.Fit,
        )
        else Box(Modifier.size(size).background(fill), Alignment.Center) {
            Text(name.take(1).uppercase(), color = palette.steel, style = serif((size.value * 0.5f).toInt()))
        }
    }
}

/** A wide picture, such as a deck's first page. Nothing when it can't be loaded. */
@Composable
fun Picture(url: String) {
    var image by remember(url) { mutableStateOf(Logos.cached(url)) }
    var failed by remember(url) { mutableStateOf(false) }
    LaunchedEffect(url) { if (image == null) { image = Logos.load(url, 1000); failed = image == null } }
    val shown = image
    val shape = Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).clearAndSetSemantics {}
    if (shown != null) Image(remember(shown) { shown.image.asImageBitmap() }, null, shape, contentScale = ContentScale.FillWidth)
    else if (!failed) Box(shape.aspectRatio(16 / 9f).background(palette.tint))
}
