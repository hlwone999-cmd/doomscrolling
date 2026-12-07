package app.tidemark.service

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import app.tidemark.MainActivity
import app.tidemark.Native
import app.tidemark.R
import org.json.JSONArray
import org.json.JSONObject

/** Posts what Rust wrote (title, body, channel, route); texts come translated from Rust. */
object Notifications {

    fun createChannels(context: Context) {
        if (Build.VERSION.SDK_INT < 26) return
        val nm = context.getSystemService(NotificationManager::class.java) ?: return
        val list = try { JSONArray(Native.channels()) } catch (e: Exception) { return }
        val channels = (0 until list.length()).map {
            val c = list.getJSONArray(it)
            NotificationChannel(c.getString(0), c.getString(1), c.getInt(2))
        }
        nm.createNotificationChannels(channels)
    }

    /** `{"id","channel","title","body","route"}` */
    fun post(context: Context, json: String) {
        if (!ServiceStatus.notificationsAllowed(context)) return
        val j = JSONObject(json)
        val id = j.getInt("id")
        val route = j.optString("route", "today")
        val open = PendingIntent.getActivity(
            context, id,
            Intent(context, MainActivity::class.java)
                .putExtra(MainActivity.EXTRA_ROUTE, route)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val body = j.optString("body")
        val n = NotificationCompat.Builder(context, j.optString("channel", "status"))
            .setSmallIcon(R.drawable.ic_stat_counter)
            .setContentTitle(j.optString("title"))
            .setContentText(body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(body))
            .setContentIntent(open)
            .setAutoCancel(true)
            .build()
        try {
            NotificationManagerCompat.from(context).notify(id, n)
        } catch (_: SecurityException) {
        }
    }

    fun cancel(context: Context, id: Int) = NotificationManagerCompat.from(context).cancel(id)
}
