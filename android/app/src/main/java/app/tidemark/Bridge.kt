package app.tidemark

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import app.tidemark.service.Jobs
import app.tidemark.service.ServiceStatus
import org.json.JSONObject
import java.lang.ref.WeakReference
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import kotlin.concurrent.thread

/**
 * What the Rust screens ask of Android. Rust calls the static [call] from its
 * own thread; anything touching the activity is posted to the main thread.
 * Answers are plain text or JSON ("" = nothing).
 */
object Bridge {
    private lateinit var app: Context
    private val main = Handler(Looper.getMainLooper())
    private var activity = WeakReference<MainActivity>(null)

    // Collected for the next "poll" from the Rust side.
    private val backPresses = AtomicInteger(0)
    private val pendingRoute = AtomicReference<String?>(null)
    private val pendingResult = AtomicReference<String?>(null)
    private val resumed = AtomicBoolean(false)

    fun init(context: Context) {
        app = context.applicationContext
    }

    fun attach(a: MainActivity) {
        activity = WeakReference(a)
    }

    fun onBack() = backPresses.incrementAndGet()
    fun onRoute(route: String) = pendingRoute.set(route)
    fun onResumed() = resumed.set(true)
    private fun result(json: JSONObject) = pendingResult.set(json.toString())

    @JvmStatic
    fun call(op: String, arg: String): String = try {
        handle(op, arg)
    } catch (e: Exception) {
        ""
    }

    private fun handle(op: String, arg: String): String {
        when (op) {
            "paths" -> return JSONObject()
                .put("db", app.getDatabasePath("tidemark.db").also { it.parentFile?.mkdirs() }.absolutePath)
                .put("files", app.filesDir.absolutePath)
                .put("locale", app.resources.configuration.locales[0].toLanguageTag())
                .toString()
            "status" -> return JSONObject()
                .put("a11y", ServiceStatus.isAccessibilityEnabled(app))
                .put("notif", ServiceStatus.notificationsAllowed(app))
                .put("battery", ServiceStatus.isIgnoringBatteryOptimizations(app))
                .put("manufacturer", Build.MANUFACTURER.lowercase())
                .toString()
            "installed" -> return if (ServiceStatus.isInstalled(app, arg)) "1" else ""
            "version" -> return ServiceStatus.versionCode(app, arg)?.toString() ?: ""
            "dark" -> return if ((app.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
                Configuration.UI_MODE_NIGHT_YES) "1" else ""
            "poll" -> {
                val back = backPresses.getAndSet(0)
                val route = pendingRoute.getAndSet(null)
                val res = pendingResult.getAndSet(null)
                val res2 = resumed.getAndSet(false)
                if (back == 0 && route == null && res == null && !res2) return ""
                return JSONObject().put("back", back).put("route", route ?: JSONObject.NULL)
                    .put("result", res ?: JSONObject.NULL).put("resumed", res2).toString()
            }
            "finish" -> onMain { it.finish() }
            "open_a11y" -> start(ServiceStatus.accessibilitySettingsIntent())
            "open_battery" -> start(ServiceStatus.batterySettingsIntent())
            "open_app_info" -> start(ServiceStatus.appDetailsIntent(app))
            "request_notif" -> onMain { a ->
                if (Build.VERSION.SDK_INT >= 33 && !ServiceStatus.notificationsAllowed(a)) {
                    a.requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS)) { resumed.set(true) }
                } else {
                    a.startActivity(
                        Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, a.packageName)
                    )
                }
            }
            "export" -> {
                val j = JSONObject(arg)
                val text = j.optString("text")
                val intent = Intent(Intent.ACTION_CREATE_DOCUMENT)
                    .addCategory(Intent.CATEGORY_OPENABLE)
                    .setType("text/csv")
                    .putExtra(Intent.EXTRA_TITLE, j.optString("name", "tidemark.csv"))
                onMain { a ->
                    a.launchActivityForResult(intent) { r ->
                        val uri = r?.data?.data
                        if (r?.resultCode != Activity.RESULT_OK || uri == null) return@launchActivityForResult
                        thread {
                            val ok = try {
                                app.contentResolver.openOutputStream(uri, "wt")!!.use { it.write(text.toByteArray()) }
                                true
                            } catch (e: Exception) {
                                false
                            }
                            result(JSONObject().put("kind", if (ok) "export_ok" else "export_failed"))
                        }
                    }
                }
            }
            "import" -> {
                val intent = Intent(Intent.ACTION_OPEN_DOCUMENT)
                    .addCategory(Intent.CATEGORY_OPENABLE)
                    .setType("*/*")
                    .putExtra(Intent.EXTRA_MIME_TYPES, arrayOf("text/csv", "text/comma-separated-values", "text/plain"))
                onMain { a ->
                    a.launchActivityForResult(intent) { r ->
                        val uri = r?.data?.data
                        if (r?.resultCode != Activity.RESULT_OK || uri == null) return@launchActivityForResult
                        thread {
                            val text = try { readLimited(uri) } catch (e: Exception) { null }
                            result(
                                if (text != null) JSONObject().put("kind", "import").put("text", text)
                                else JSONObject().put("kind", "import_failed")
                            )
                        }
                    }
                }
            }
            "share" -> onMain { a ->
                val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, arg)
                a.startActivity(Intent.createChooser(send, null))
            }
            "changed" -> Jobs.notifyChanged(app, replan = arg == "replan")
            "widget" -> Jobs.notifyChanged(app, replan = false)
        }
        return ""
    }

    /** At most 5 MB: a CSV export of years of daily rows is far smaller. */
    private fun readLimited(uri: Uri): String? {
        app.contentResolver.openInputStream(uri)?.use { input ->
            val bytes = input.readNBytesCompat(5 * 1024 * 1024 + 1)
            if (bytes.size > 5 * 1024 * 1024) return null
            return String(bytes, Charsets.UTF_8)
        }
        return null
    }

    private fun java.io.InputStream.readNBytesCompat(max: Int): ByteArray {
        val out = java.io.ByteArrayOutputStream()
        val buf = ByteArray(8192)
        while (out.size() < max) {
            val n = read(buf, 0, minOf(buf.size, max - out.size()))
            if (n < 0) break
            out.write(buf, 0, n)
        }
        return out.toByteArray()
    }

    private fun start(intent: Intent) = onMain { a ->
        try {
            intent.removeFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            a.startActivity(intent)
        } catch (e: Exception) {
            try { a.startActivity(Intent(Settings.ACTION_SETTINGS)) } catch (_: Exception) {}
        }
    }

    private fun onMain(f: (MainActivity) -> Unit) {
        main.post {
            val a = activity.get() ?: return@post
            if (!a.isFinishing) try { f(a) } catch (_: Exception) {}
        }
    }
}
