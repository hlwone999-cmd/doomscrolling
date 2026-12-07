package app.tidemark

import android.app.Application
import android.os.Build
import android.os.Process
import androidx.lifecycle.ProcessLifecycleInitializer
import androidx.startup.AppInitializer
import app.tidemark.service.Jobs
import app.tidemark.service.Notifications
import java.io.File

/**
 * Two processes share one SQLite file:
 *  - the main process runs the accessibility service, jobs, widget and boot
 *    receiver (all calling Rust through [Native]);
 *  - `:ui` runs [MainActivity], whose screens are the Rust UI (Transcendence)
 *    in a WebView, talking to Android through [Bridge].
 */
class App : Application() {
    override fun onCreate() {
        super.onCreate()
        if (isUiProcess()) {
            Bridge.init(this)
            // androidx.startup only runs in the main process; WryActivity waits
            // for ProcessLifecycleOwner before starting Rust, so start it here.
            AppInitializer.getInstance(this).initializeComponent(ProcessLifecycleInitializer::class.java)
            return
        }
        Native.init(filesDir.absolutePath, dbPath(), locale())
        Notifications.createChannels(this)
        Jobs.schedule(this)
    }

    fun dbPath(): String {
        val f = getDatabasePath("tidemark.db")
        f.parentFile?.mkdirs()
        return f.absolutePath
    }

    fun locale(): String = resources.configuration.locales[0].toLanguageTag()

    private fun isUiProcess(): Boolean {
        val name = if (Build.VERSION.SDK_INT >= 28) Application.getProcessName() else try {
            File("/proc/${Process.myPid()}/cmdline").readText().trimEnd('\u0000')
        } catch (_: Exception) {
            ""
        }
        return name.endsWith(":ui")
    }
}
