package id.metatron.app

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.content.pm.PackageManager
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.unit.dp
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import com.google.android.gms.tasks.Task
import com.google.firebase.FirebaseApp
import com.google.firebase.FirebaseOptions
import com.google.firebase.messaging.FirebaseMessaging
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject

private const val CHANNEL = "kevin"

/**
 * Kevin's alerts as notifications on this phone. The server uses WhatsApp or
 * Telegram for whoever has them off, so it has to know when that changes.
 */
class Push(private val context: Context, private val api: Api, private val prefs: SharedPreferences, private val scope: CoroutineScope) {
    init {
        // The Firebase project "metatron". These values are not secret.
        FirebaseApp.initializeApp(context, FirebaseOptions.Builder()
            .setProjectId("metatron-a1539").setGcmSenderId("100592893580")
            .setApplicationId("1:100592893580:android:6c17c43f83f467e173c5a9").setApiKey("AIzaSyCIdper_eQP6wFGfIe4DAvXOenMls4s-Bs").build())
        NotificationManagerCompat.from(context).createNotificationChannel(
            NotificationChannel(CHANNEL, "Kevin", NotificationManager.IMPORTANCE_HIGH))
    }

    /** The account that wants notifications on this phone. */
    private var wanted by mutableStateOf(prefs.getString("push", null))
    private var hidden by mutableStateOf(prefs.getString("push_later", null))
    /** The phone's own setting. */
    private var allowed by mutableStateOf(allowedNow())

    private fun allowedNow(): Boolean {
        val all = NotificationManagerCompat.from(context)
        return all.areNotificationsEnabled() && all.getNotificationChannelCompat(CHANNEL)?.importance != NotificationManager.IMPORTANCE_NONE
    }

    fun on(me: Me) = wanted == me.id && allowed
    /** Whether the dashboard should offer them. */
    fun offer(me: Me) = !on(me) && hidden != me.id
    fun later(me: Me) { hidden = me.id; prefs.edit().putString("push_later", me.id).apply() }

    /** Whether the phone's permission question was shown before. */
    var asked: Boolean
        get() = prefs.getBoolean("push_asked", false)
        set(v) = prefs.edit().putBoolean("push_asked", v).apply()

    private fun want(id: String?) { wanted = id; prefs.edit().putString("push", id).apply() }

    /** False when the phone itself blocks them; they start once that changes. */
    suspend fun turnOn(me: Me): Boolean {
        want(me.id)
        allowed = allowedNow()
        if (!allowed) return false
        try { register() } catch (e: ApiError) { want(null); throw e }
        return true
    }

    suspend fun turnOff(me: Me) {
        api.send("DELETE", "/push/device")
        if (wanted == me.id) want(null)
        later(me)
    }

    /** Tells the server how it stands, at every start and return to the app. */
    fun check(me: Me) {
        val before = allowed
        allowed = allowedNow()
        if (wanted == me.id && (allowed || before)) scope.launch { sync() }
    }

    /** After a change while nobody was looking. */
    suspend fun sync() {
        if (wanted == null || !api.hasSession) return
        allowed = allowedNow()
        try { if (allowed) register() else api.send("DELETE", "/push/device") } catch (_: ApiError) {}
    }

    private suspend fun register() {
        val token = try { FirebaseMessaging.getInstance().token.await() }
        catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
            throw ApiError(0, "Notifications couldn't be turned on. Please try again.")
        }
        api.send("PUT", "/push/device", buildJsonObject {
            put("token", JsonPrimitive(token)); put("platform", JsonPrimitive("android"))
        })
    }

    /** What was already shown goes too. */
    fun signedOut() = NotificationManagerCompat.from(context).cancelAll()

    fun show(message: RemoteMessage) {
        val text = message.data["text"] ?: return
        // For an account that has signed out here, or another one.
        if (!api.hasSession || message.data["user"] != wanted) return
        allowed = allowedNow()
        if (ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED && Build.VERSION.SDK_INT >= 33) return
        val id = message.messageId.hashCode()
        val open = Intent(context, MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
            .putExtra(Opened.USER, message.data["user"]).putExtra(Opened.MATCH, message.data["match"])
        val note = NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.chat)
            .setColor(0xFF6C5CE7.toInt())
            .setContentTitle("Kevin")
            .setContentText(text)
            .setStyle(NotificationCompat.BigTextStyle().bigText(text))
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setAutoCancel(true)
            .setContentIntent(PendingIntent.getActivity(context, id, open, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT))
            .build()
        NotificationManagerCompat.from(context).notify(id, note)
    }
}

/** A tapped notification: the match it is about, or the chat. */
data class Opened(val user: String, val match: String?) {
    companion object {
        const val USER = "push_user"
        const val MATCH = "push_match"
        fun from(intent: Intent): Opened? {
            // Coming back from the recent apps repeats the old tap.
            if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return null
            return Opened(intent.getStringExtra(USER) ?: return null, intent.getStringExtra(MATCH))
        }
    }
}

private suspend fun <T> Task<T>.await(): T = suspendCancellableCoroutine { c ->
    addOnCompleteListener { t -> if (c.isActive) t.exception?.let(c::resumeWithException) ?: c.resume(t.result) }
}

class PushService : FirebaseMessagingService() {
    private val session get() = (application as MetatronApp).session
    override fun onNewToken(token: String) { session.launch { push.sync() } }
    override fun onMessageReceived(message: RemoteMessage) { session.launch { push.show(message) } }
}

/** Notifications were allowed or blocked in the phone's settings. */
class PushSettingReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val done = goAsync()
        (context.applicationContext as MetatronApp).session.launch { try { push.sync() } finally { done.finish() } }
    }
}

/** Turns notifications on, asking the phone's permission when it needs to. */
@Composable
fun rememberPushSwitch(me: Me, push: Push, work: Work): () -> Unit {
    val activity = LocalActivity.current ?: return {}
    fun settings() = activity.startActivity(
        Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, activity.packageName))
    fun asksAgain() = Build.VERSION.SDK_INT >= 33 && activity.shouldShowRequestPermissionRationale(Manifest.permission.POST_NOTIFICATIONS)
    fun missing() = Build.VERSION.SDK_INT >= 33 && activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { yes ->
        if (yes) work.run { if (!push.turnOn(me)) settings() }
    }
    return {
        if (!missing()) work.run { if (!push.turnOn(me)) settings() }
        // Android stops asking after two times "Don't allow".
        else if (push.asked && !asksAgain()) work.run { push.turnOn(me); settings() }
        else { push.asked = true; ask.launch(Manifest.permission.POST_NOTIFICATIONS) }
    }
}

@Composable
fun PushCard(me: Me, push: Push, work: Work) = Card {
    val turnOn = rememberPushSwitch(me, push, work)
    Text("Turn on notifications", style = serif(23))
    Muted("Kevin tells you here about intros and strong matches.")
    work.problem?.let { Bad(it) }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Pill("Turn on", busy = work.busy != null, onClick = turnOn)
        Pill("Not now", primary = false) { push.later(me) }
    }
}
