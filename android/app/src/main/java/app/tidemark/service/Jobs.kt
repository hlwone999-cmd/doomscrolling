package app.tidemark.service

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.widget.RemoteViews
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.Worker
import androidx.work.WorkerParameters
import androidx.work.workDataOf
import app.tidemark.MainActivity
import app.tidemark.Native
import app.tidemark.R
import org.json.JSONObject
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

/** Rust's [app.tidemark.Native] callbacks for jobs, the widget and the boot receiver. */
class JobHost(private val context: Context) {
    @Suppress("unused") // called from Rust
    fun host(op: String, arg: String): String {
        when (op) {
            "notify" -> Notifications.post(context, arg)
            "cancel_notify" -> arg.toIntOrNull()?.let { Notifications.cancel(context, it) }
            "widget" -> CounterWidget.refresh(context)
        }
        return ""
    }
}

/**
 * Background work, all decided in Rust (`jobs.rs`):
 *  - health (every 15 min): tell the user when counting stopped;
 *  - prune (daily): drop events past the retention window;
 *  - rollover, daily summary and weekly report at clock times Rust plans.
 */
object Jobs {
    private const val KEY = "job"
    private val CLOCK = listOf("rollover", "daily_summary", "weekly_report")

    fun schedule(context: Context) {
        val wm = WorkManager.getInstance(context)
        wm.enqueueUniquePeriodicWork(
            "health", ExistingPeriodicWorkPolicy.KEEP,
            PeriodicWorkRequestBuilder<JobWorker>(15, TimeUnit.MINUTES).setInputData(workDataOf(KEY to "health")).build(),
        )
        wm.enqueueUniquePeriodicWork(
            "prune", ExistingPeriodicWorkPolicy.KEEP,
            PeriodicWorkRequestBuilder<JobWorker>(1, TimeUnit.DAYS).setInputData(workDataOf(KEY to "prune")).build(),
        )
        scheduleClock(context)
    }

    /** (Re)plan the clock-time jobs; -1 from Rust means that one is off. */
    fun scheduleClock(context: Context) {
        val plan = try { JSONObject(Native.jobPlan(System.currentTimeMillis())) } catch (e: Exception) { return }
        val wm = WorkManager.getInstance(context)
        for (name in CLOCK) {
            val delay = plan.optLong(name, -1)
            if (delay < 0) {
                wm.cancelUniqueWork(name)
            } else {
                wm.enqueueUniqueWork(
                    name, ExistingWorkPolicy.REPLACE,
                    OneTimeWorkRequestBuilder<JobWorker>()
                        .setInitialDelay(delay, TimeUnit.MILLISECONDS)
                        .setInputData(workDataOf(KEY to name))
                        .build(),
                )
            }
        }
    }

    fun run(context: Context, name: String) {
        Native.runJob(JobHost(context), name, ServiceStatus.isAccessibilityEnabled(context), System.currentTimeMillis())
    }

    /** From the `:ui` process: settings changed (replan jobs) or data changed (widget). */
    fun notifyChanged(context: Context, replan: Boolean) {
        context.sendBroadcast(
            Intent(ChangeReceiver.ACTION).setClass(context, ChangeReceiver::class.java).putExtra("replan", replan)
        )
    }

    class JobWorker(context: Context, params: WorkerParameters) : Worker(context, params) {
        override fun doWork(): Result {
            val name = inputData.getString(KEY) ?: return Result.success()
            Jobs.run(applicationContext, name)
            if (name in CLOCK) Jobs.scheduleClock(applicationContext)
            return Result.success()
        }
    }
}

/** Runs in the main process (where jobs and the widget live). Not exported. */
class ChangeReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != ACTION) return
        if (intent.getBooleanExtra("replan", false)) Jobs.scheduleClock(context)
        CounterWidget.refresh(context)
    }

    companion object {
        const val ACTION = "app.tidemark.CHANGED"
    }
}

/**
 * After a reboot or an app update: close any session the old process left
 * open, warn if counting should be on but the service is off, re-plan jobs.
 */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_BOOT_COMPLETED && intent.action != Intent.ACTION_MY_PACKAGE_REPLACED) return
        val pending = goAsync()
        val app = context.applicationContext
        thread {
            try {
                Jobs.run(app, "boot")
                Jobs.schedule(app)
            } finally {
                pending.finish()
            }
        }
    }
}

/** Home-screen widget: today's count and a severity word. Local only. */
class CounterWidget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        refresh(context)
    }

    companion object {
        fun refresh(context: Context) {
            val manager = AppWidgetManager.getInstance(context) ?: return
            val ids = manager.getAppWidgetIds(ComponentName(context, CounterWidget::class.java))
            if (ids.isEmpty()) return
            val j = try {
                JSONObject(Native.widgetData(ServiceStatus.isAccessibilityEnabled(context), System.currentTimeMillis()))
            } catch (e: Exception) {
                return
            }
            val open = PendingIntent.getActivity(
                context, 0, Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
            val views = RemoteViews(context.packageName, R.layout.widget_counter).apply {
                setTextViewText(R.id.widget_count, j.optString("count"))
                setTextViewText(R.id.widget_label, j.optString("label"))
                setTextViewText(R.id.widget_severity, j.optString("severity"))
                setContentDescription(R.id.widget_root, j.optString("cd"))
                setOnClickPendingIntent(R.id.widget_root, open)
            }
            manager.updateAppWidget(ids, views)
        }
    }
}
