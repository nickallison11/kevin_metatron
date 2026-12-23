package id.metatron.app

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.io.File
import java.io.IOException
import java.net.ConnectException
import java.net.NoRouteToHostException
import java.net.UnknownHostException
import java.security.KeyStore
import java.time.Instant
import java.time.OffsetDateTime
import java.util.concurrent.TimeUnit
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNamingStrategy
import okhttp3.Call
import okhttp3.Callback
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.MultipartBody
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response

/** status 0: no answer from the server. maybeSent: the server may still have received the request. */
class ApiError(val status: Int, override val message: String, val maybeSent: Boolean = false) : Exception(message) {
    companion object {
        const val OFFLINE = "Can't reach metatron. Check your connection."
        fun signedOut() = ApiError(401, "Please sign in again.")
    }
}

object Dates : KSerializer<Instant> {
    override val descriptor = PrimitiveSerialDescriptor("Instant", PrimitiveKind.STRING)
    override fun deserialize(decoder: Decoder): Instant = try {
        OffsetDateTime.parse(decoder.decodeString()).toInstant()
    } catch (e: java.time.format.DateTimeParseException) {
        throw SerializationException(e)
    }
    override fun serialize(encoder: Encoder, value: Instant) = encoder.encodeString(value.toString())
}

enum class Role { Founder, Investor, Connector }

@Serializable
data class Me(
    val id: String,
    val email: String,
    val role: String,
    val isBasic: Boolean,
    val isPro: Boolean,
    val firstName: String? = null,
    val lastName: String? = null,
    val telegramId: String? = null,
    val whatsappNumber: String? = null,
    /** App picked at sign-up; null for older accounts. */
    val preferredChannel: String? = null,
    @Serializable(with = Dates::class) val channelConnectedAt: Instant? = null,
    val totpEnabled: Boolean = false,
    val backupCodesRemaining: Int = 0,
) {
    /** The one messaging app linked to the account. */
    val messagingApp get() = if (telegramId.filled != null) "Telegram" else if (whatsappNumber.filled != null) "WhatsApp" else null
    /** Kevin can reach them on WhatsApp or Telegram. */
    val connected get() = channelConnectedAt != null && messagingApp != null
    val kind get() = when (role) { "INVESTOR" -> Role.Investor; "STARTUP" -> Role.Founder; else -> Role.Connector }
    val name get() = listOfNotNull(firstName, lastName).map { it.trim() }.filter { it.isNotEmpty() }.joinToString(" ").ifEmpty { email }
    val paid get() = isBasic || isPro
    val plan get() = if (isPro) "Pro" else if (isBasic) "Basic" else "Free"
}

@Serializable
data class LoginAnswer(
    val token: String? = null,
    val refreshToken: String? = null,
    val partialToken: String? = null,
    val requires_2fa: Boolean = false,
)

/**
 * Talks to the backend. Access tokens last 20 minutes and stay in memory; the
 * refresh token is single-use and kept encrypted on the phone.
 * Everything here runs on the main thread except the network itself.
 */
class Api(private val vault: Vault, private val scope: CoroutineScope) {
    private val http = OkHttpClient.Builder()
        // A resend by the library could post a message to Kevin twice.
        .retryOnConnectionFailure(false)
        .connectTimeout(15, TimeUnit.SECONDS)
        .readTimeout(150, TimeUnit.SECONDS) // Kevin can take a while.
        .callTimeout(150, TimeUnit.SECONDS)
        .build()
    private var access: String? = null
    private var refreshing: Deferred<String>? = null

    val hasSession get() = vault.read() != null

    suspend fun signIn(email: String, password: String) =
        keep(read(raw("POST", "/auth/login", json(mapOf("email" to email, "password" to password)), null)))

    suspend fun signIn2fa(code: String, partial: String) =
        keep(read(raw("POST", "/auth/2fa/login", json(mapOf("code" to code, "partial_token" to partial)), null)))

    suspend fun signUp(email: String, code: String, password: String) =
        keep(read(raw("POST", "/auth/signup/verify", json(mapOf("email" to email, "code" to code, "password" to password)), null)))

    /** A request from someone who isn't signed in. */
    suspend fun visitor(path: String, body: Map<String, String>) = raw("POST", path, json(body), null)

    /** Signs out the other devices; this one gets new tokens. */
    suspend fun changePassword(current: String, new: String) =
        keep(read(confirmed("/auth/change-password", mapOf("current_password" to current, "new_password" to new))))
    suspend fun changeEmail(new: String, password: String) = confirmed("/auth/change-email", mapOf("current_password" to password, "new_email" to new))

    /**
     * Here a 401 means the typed password is wrong, not that the sign-in
     * ended, so the token is checked first.
     */
    private suspend fun confirmed(path: String, body: Map<String, String>): String {
        authed("GET", "/auth/me", null)
        return try { raw("PUT", path, json(body), access) }
        catch (e: ApiError) { throw if (e.status == 401) ApiError(403, "That's not your current password.") else e }
    }

    private fun keep(a: LoginAnswer): LoginAnswer {
        if (a.token != null && a.refreshToken != null) { vault.write(a.refreshToken); access = a.token }
        return a
    }

    suspend fun signOut() {
        val token = vault.read()
        refreshing?.cancel(); refreshing = null
        access = null; vault.delete()
        if (token != null) try {
            raw("POST", "/auth/logout", json(mapOf("refresh_token" to token)), null)
        } catch (_: ApiError) {}
    }

    suspend inline fun <reified T> get(path: String): T = read(authed("GET", path, null))
    suspend inline fun <reified T> post(path: String, body: Map<String, String>? = null): T = read(run(path, body))
    /** A POST whose answer doesn't matter. */
    suspend fun run(path: String, body: Map<String, String>? = null) = authed("POST", path, body?.let(::json) ?: ByteArray(0).toRequestBody())

    /** Any other request with a JSON body. */
    suspend fun send(method: String, path: String, body: JsonElement? = null) =
        authed(method, path, body?.toString()?.toRequestBody(JSON) ?: if (method == "DELETE") null else ByteArray(0).toRequestBody())
    suspend inline fun <reified T> ask(method: String, path: String, body: JsonElement? = null): T = read(send(method, path, body))

    /** Sends a file. Kevin may read it before the answer comes. */
    suspend fun upload(path: String, name: String, file: RequestBody) =
        authed("POST", path, MultipartBody.Builder().setType(MultipartBody.FORM).addFormDataPart("file", name, file).build(), timeout = 300)

    fun json(body: Map<String, String>): RequestBody = format.encodeToString(body).toRequestBody(JSON)

    inline fun <reified T> read(text: String): T = try {
        format.decodeFromString<T>(text)
    } catch (_: IllegalArgumentException) {
        throw ApiError(500, "metatron sent something this app can't read. Please update the app.")
    }

    suspend fun authed(method: String, path: String, body: RequestBody?, timeout: Long? = null): String {
        val token = access ?: refresh()
        try {
            return raw(method, path, body, token, timeout)
        } catch (e: ApiError) {
            if (e.status != 401) throw e
            if (access == token) access = null
            return raw(method, path, body, access ?: refresh(), timeout)
        }
    }

    /**
     * One refresh at a time: a second one with the same token would look like
     * theft to the server and sign out every device. It runs on its own, so
     * leaving a screen can't lose the new token.
     */
    private suspend fun refresh(): String {
        val task = refreshing ?: scope.async { rotate() }.also { t ->
            refreshing = t
            t.invokeOnCompletion { if (refreshing === t) refreshing = null }
        }
        return try {
            task.await()
        } catch (e: kotlinx.coroutines.CancellationException) {
            // Cancelled by signing out, not because our caller went away.
            if (task.isCancelled) throw ApiError.signedOut()
            throw e
        }
    }

    private suspend fun rotate(): String {
        val old = vault.read() ?: throw ApiError.signedOut()
        var tries = 0
        while (true) {
            try {
                val a: LoginAnswer = read(raw("POST", "/auth/refresh", json(mapOf("refresh_token" to old)), null, timeout = 8))
                // Signed out while this was running: don't bring it back.
                if (vault.read() != old || a.token == null) throw ApiError.signedOut()
                a.refreshToken?.let { vault.write(it) }
                access = a.token
                return a.token
            } catch (e: ApiError) {
                if (e.status == 401) {
                    if (vault.read() == old) { access = null; vault.delete() }
                    throw ApiError.signedOut()
                }
                // The answer may have been lost; the server takes the old
                // token again for 30 seconds.
                if (e.status != 0 || tries >= 2) throw e
                tries += 1
                delay(1000)
            }
        }
    }

    private suspend fun raw(method: String, path: String, body: RequestBody?, token: String?, timeout: Long? = null): String {
        val request = Request.Builder().url(BuildConfig.API + path).method(method, body)
        if (token != null) request.header("Authorization", "Bearer $token")
        val client = if (timeout == null) http else http.newBuilder().callTimeout(timeout, TimeUnit.SECONDS).readTimeout(timeout, TimeUnit.SECONDS).writeTimeout(timeout, TimeUnit.SECONDS).build()
        val (status, text) = try {
            client.newCall(request.build()).answer()
        } catch (e: IOException) {
            val neverLeft = e is UnknownHostException || e is ConnectException || e is NoRouteToHostException
            throw ApiError(0, ApiError.OFFLINE, maybeSent = !neverLeft)
        }
        if (status in 200..299) return text
        // Our own errors are short plain text; a proxy's are HTML.
        val ours = status < 500 && text.isNotEmpty() && text.length < 1500 && !text.startsWith("<")
        throw ApiError(status, if (ours) text else "metatron isn't responding right now. Please try again.")
    }

    private suspend fun Call.answer(): Pair<Int, String> = suspendCancellableCoroutine { c ->
        c.invokeOnCancellation { cancel() }
        enqueue(object : Callback {
            override fun onFailure(call: Call, e: IOException) { if (c.isActive) c.resumeWithException(e) }
            override fun onResponse(call: Call, response: Response) {
                val r = runCatching { response.use { it.code to it.body.string() } }
                if (c.isActive) r.fold({ c.resume(it) }, { c.resumeWithException(it) })
            }
        })
    }

    companion object {
        val JSON = "application/json".toMediaType()

        @OptIn(ExperimentalSerializationApi::class)
        val format = Json { ignoreUnknownKeys = true; namingStrategy = JsonNamingStrategy.SnakeCase }
    }
}

/** The refresh token, encrypted with a key that never leaves this phone and is not in backups. */
class Vault(context: Context) {
    private val file = File(context.noBackupFilesDir, "session")
    private var known: String? = null
    private var loaded = false

    fun read(): String? {
        if (!loaded) {
            known = try {
                if (file.exists()) open(file.readText()) else null
            } catch (_: Exception) {
                // The phone dropped the key (it can after a restore): sign in again.
                file.delete(); null
            }
            loaded = true
        }
        return known
    }

    fun write(value: String) {
        try {
            // Written beside the old one and swapped in, so a crash can't leave half a token.
            val next = File(file.path + ".new")
            next.writeText(seal(value))
            if (!next.renameTo(file)) throw IOException("rename")
        } catch (_: Exception) {
            throw ApiError(500, "Couldn't save your sign-in on this phone.")
        }
        known = value; loaded = true
    }

    fun delete() { file.delete(); known = null; loaded = true }

    private fun seal(text: String): String {
        val c = Cipher.getInstance(MODE).apply { init(Cipher.ENCRYPT_MODE, key()) }
        return Base64.encodeToString(c.iv + c.doFinal(text.toByteArray()), Base64.NO_WRAP)
    }

    private fun open(text: String): String {
        val b = Base64.decode(text, Base64.NO_WRAP)
        val c = Cipher.getInstance(MODE).apply { init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, b, 0, 12)) }
        return String(c.doFinal(b, 12, b.size - 12))
    }

    private fun key(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(NAME, null) as? SecretKey)?.let { return it }
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").apply {
            init(
                KeyGenParameterSpec.Builder(NAME, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .build()
            )
        }.generateKey()
    }

    private companion object {
        const val NAME = "session"
        const val MODE = "AES/GCM/NoPadding"
    }
}

fun jsonOf(vararg fields: Pair<String, String?>) = kotlinx.serialization.json.JsonObject(fields.associate { (k, v) -> k to kotlinx.serialization.json.JsonPrimitive(v) })
