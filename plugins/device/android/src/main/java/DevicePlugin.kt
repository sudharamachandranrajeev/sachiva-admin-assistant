package dev.sachiva.device

import android.app.Activity
import android.app.AlarmManager
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import android.provider.Settings
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import android.view.View
import android.webkit.WebView
import androidx.core.content.FileProvider
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.KeyStore
import java.security.MessageDigest
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

@InvokeArg
class FetchArgs {
    var url: String = ""
}

@InvokeArg
class ApkArgs {
    var apkUrl: String = ""
    var sumsUrl: String = ""
    var name: String = ""
}

@InvokeArg
class KeyArgs {
    var mayCreate: Boolean = false
    var key: String? = null
}

// The database key is random, and is stored only wrapped (AES-GCM) by a key
// that never leaves the Android Keystore.
@TauriPlugin
class DevicePlugin(private val activity: Activity) : Plugin(activity) {
    override fun load(webView: WebView) {
        // Edge-to-edge is required on newer Android versions. Fit the whole
        // WebView inside system bars, cutouts and the keyboard, including HTML
        // dialogs and fixed controls; WebView's CSS safe-area values can be zero.
        val content = activity.findViewById<View>(android.R.id.content)
        ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
            val safe = insets.getInsets(
                WindowInsetsCompat.Type.systemBars() or
                    WindowInsetsCompat.Type.displayCutout() or
                    WindowInsetsCompat.Type.ime()
            )
            view.setPadding(safe.left, safe.top, safe.right, safe.bottom)
            WindowInsetsCompat.CONSUMED
        }
        ViewCompat.requestApplyInsets(content)
    }

    private val prefs = activity.getSharedPreferences("sachiva-device", Context.MODE_PRIVATE)
    private val alias = "sachiva-db-wrap"

    private fun wrapKey(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(alias, null) as? SecretKey)?.let { return it }
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        gen.init(
            KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build()
        )
        return gen.generateKey()
    }

    private fun store(hex: String) {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, wrapKey())
        val sealed = cipher.iv + cipher.doFinal(hex.toByteArray(Charsets.US_ASCII))
        // commit, not apply: the key must be on disk before the database is made.
        check(prefs.edit().putString("wrapped", Base64.encodeToString(sealed, Base64.NO_WRAP)).commit())
    }

    private fun load(): String? {
        val sealed = prefs.getString("wrapped", null)?.let { Base64.decode(it, Base64.NO_WRAP) } ?: return null
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, wrapKey(), GCMParameterSpec(128, sealed, 0, 12))
        return String(cipher.doFinal(sealed, 12, sealed.size - 12), Charsets.US_ASCII)
    }

    @Command
    fun dbKey(invoke: Invoke) {
        val args = invoke.parseArgs(KeyArgs::class.java)
        try {
            val result = JSObject()
            val existing = load()
            if (existing != null) {
                result.put("key", existing)
                result.put("created", false)
            } else if (args.mayCreate) {
                val raw = ByteArray(32).also { SecureRandom().nextBytes(it) }
                val hex = raw.joinToString("") { "%02x".format(it) }
                store(hex)
                result.put("key", hex)
                result.put("created", true)
            } else {
                result.put("created", false)
            }
            invoke.resolve(result)
        } catch (e: Exception) {
            // Never replace a key that cannot be read: the database would be lost.
            invoke.reject("the stored database key cannot be read: ${e.message}")
        }
    }

    @Command
    fun setDbKey(invoke: Invoke) {
        val args = invoke.parseArgs(KeyArgs::class.java)
        val hex = args.key
        if (hex == null || hex.length != 64) {
            invoke.reject("a key is 64 hex digits")
            return
        }
        try {
            store(hex)
            invoke.resolve()
        } catch (e: Exception) {
            invoke.reject("could not store the key: ${e.message}")
        }
    }

    @Command
    fun alarmAccess(invoke: Invoke) {
        val alarms = activity.getSystemService(Context.ALARM_SERVICE) as AlarmManager
        val power = activity.getSystemService(Context.POWER_SERVICE) as PowerManager
        val result = JSObject()
        result.put("exact", Build.VERSION.SDK_INT < Build.VERSION_CODES.S || alarms.canScheduleExactAlarms())
        result.put("batteryUnrestricted", power.isIgnoringBatteryOptimizations(activity.packageName))
        invoke.resolve(result)
    }

    @Command
    fun openAlarmSettings(invoke: Invoke) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            open(Intent(Settings.ACTION_REQUEST_SCHEDULE_EXACT_ALARM, Uri.parse("package:" + activity.packageName)))
        }
        invoke.resolve()
    }

    @Command
    fun openBatterySettings(invoke: Invoke) {
        val ask = Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:" + activity.packageName))
        if (!open(ask)) open(Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS))
        invoke.resolve()
    }

    // Starting another app's launcher activity needs no package visibility.
    @Command
    fun openTailscale(invoke: Invoke) {
        val launch = Intent(Intent.ACTION_MAIN)
            .addCategory(Intent.CATEGORY_LAUNCHER)
            .setPackage("com.tailscale.ipn")
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        val ret = JSObject()
        ret.put("opened", open(launch))
        invoke.resolve(ret)
    }

    private fun open(intent: Intent): Boolean =
        try {
            activity.startActivity(intent)
            true
        } catch (e: ActivityNotFoundException) {
            false
        }

    // Updates come only from Sachiva's own GitHub releases, over HTTPS.
    private val releases = "https://github.com/sudharamachandranrajeev/sachiva-admin-assistant/releases/"

    private fun get(url: String): HttpURLConnection {
        require(url.startsWith(releases)) { "not a Sachiva release address" }
        val c = URL(url).openConnection() as HttpURLConnection
        c.connectTimeout = 15_000
        c.readTimeout = 60_000
        c.setRequestProperty("User-Agent", "Sachiva")
        if (c.responseCode != 200) throw IllegalStateException("the server answered ${c.responseCode}")
        return c
    }

    @Command
    fun fetchText(invoke: Invoke) {
        val args = invoke.parseArgs(FetchArgs::class.java)
        Thread {
            try {
                val text = get(args.url).inputStream.use { it.readBytes().toString(Charsets.UTF_8) }
                val result = JSObject()
                result.put("text", text)
                invoke.resolve(result)
            } catch (e: Exception) {
                invoke.reject("could not reach the update server: ${e.message}")
            }
        }.start()
    }

    // Download the APK, check it against SHA256SUMS.txt from the same release,
    // and hand it to Android's installer. Android itself refuses an APK that is
    // not signed with the same key as the installed app.
    @Command
    fun installApk(invoke: Invoke) {
        val args = invoke.parseArgs(ApkArgs::class.java)
        if (!args.name.matches(Regex("[A-Za-z0-9._-]+\\.apk"))) {
            invoke.reject("odd file name")
            return
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O && !activity.packageManager.canRequestPackageInstalls()) {
            open(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:" + activity.packageName)))
            invoke.reject("Allow Sachiva to install updates in the page that opened, then try again.")
            return
        }
        Thread {
            val dir = File(activity.filesDir, "updates").apply { mkdirs() }
            val file = File(dir, args.name)
            try {
                val sums = get(args.sumsUrl).inputStream.use { it.readBytes().toString(Charsets.UTF_8) }
                val want = sums.lineSequence()
                    .map { it.trim().split(Regex("\\s+")) }
                    .firstOrNull { it.size == 2 && it[1].removePrefix("*") == args.name }
                    ?.get(0)?.lowercase()
                    ?: throw IllegalStateException("${args.name} is not listed in SHA256SUMS.txt")
                dir.listFiles()?.forEach { it.delete() }
                val digest = MessageDigest.getInstance("SHA-256")
                get(args.apkUrl).inputStream.use { input ->
                    file.outputStream().use { out ->
                        val buf = ByteArray(64 * 1024)
                        while (true) {
                            val n = input.read(buf)
                            if (n < 0) break
                            digest.update(buf, 0, n)
                            out.write(buf, 0, n)
                        }
                    }
                }
                val got = digest.digest().joinToString("") { "%02x".format(it) }
                if (got != want) {
                    file.delete()
                    throw IllegalStateException("the download is damaged (checksum does not match)")
                }
                val uri = FileProvider.getUriForFile(activity, activity.packageName + ".sachiva.updates", file)
                val intent = Intent(Intent.ACTION_VIEW)
                    .setDataAndType(uri, "application/vnd.android.package-archive")
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
                activity.runOnUiThread { open(intent) }
                invoke.resolve()
            } catch (e: Exception) {
                file.delete()
                invoke.reject("the update could not be downloaded: ${e.message}")
            }
        }.start()
    }
}
