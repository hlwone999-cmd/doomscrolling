package app.tidemark.service

import android.accessibilityservice.AccessibilityService
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.res.Configuration
import android.graphics.Rect
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction
import android.view.accessibility.AccessibilityWindowInfo
import androidx.core.content.ContextCompat
import app.tidemark.MainActivity
import app.tidemark.Native

/**
 * The counting service. All decisions (which screen is a short-video feed,
 * when a video counts, goals, blocking, the overlay's content) are made in
 * Rust (`service.rs`). This class only does what needs Java objects:
 *
 *  - passes events in (`Native.svc*`),
 *  - answers [host] calls: structure-only dumps of the app's window (class,
 *    view id, bounds, scroll actions; never text or descriptions), holding
 *    the pager node, timers, overlay windows, notifications.
 *
 * Everything runs on the main thread.
 */
class ReelService : AccessibilityService() {

    private val handler = Handler(Looper.getMainLooper())
    private val timers = HashMap<String, Runnable>()
    private lateinit var overlays: Overlays
    private var connected = false

    /** Nodes of the last window dump, by line index (for "hold"). */
    private var lastNodes: List<AccessibilityNodeInfo> = emptyList()
    private var held: AccessibilityNodeInfo? = null

    private val screenOff = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            if (intent.action == Intent.ACTION_SCREEN_OFF && connected) {
                Native.svcScreenOff(this@ReelService, now())
            }
        }
    }

    override fun onServiceConnected() {
        super.onServiceConnected()
        overlays = Overlays(
            this,
            onTap = { if (connected) Native.svcOverlayTap(this, now()) },
            onMoved = { x, y -> if (connected) Native.svcOverlayMoved(this, x, y) },
            onCard = { a -> if (connected) Native.svcCard(this, a, now()) },
            onBlock = { a -> if (connected) Native.svcBlock(this, a, now()) },
        )
        connected = true
        ContextCompat.registerReceiver(
            this, screenOff, IntentFilter(Intent.ACTION_SCREEN_OFF), ContextCompat.RECEIVER_NOT_EXPORTED,
        )
        Native.svcConnected(this, now())
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent?) {
        if (event == null || !connected) return
        val pkg = event.packageName?.toString() ?: return
        if (pkg == packageName) return // our own overlays and screens
        val now = now()
        if (event.eventType == AccessibilityEvent.TYPE_VIEW_SCROLLED) {
            val source = if (pkg in TRACKED) describeSource(event) else ""
            val dy = if (Build.VERSION.SDK_INT >= 28) event.scrollDeltaY else 0
            val dx = if (Build.VERSION.SDK_INT >= 28) event.scrollDeltaX else 0
            Native.svcScroll(this, pkg, source, event.fromIndex, event.toIndex, event.itemCount, event.scrollY, dy, dx, now)
        } else {
            Native.svcEvent(this, event.eventType, pkg, now)
        }
    }

    override fun onInterrupt() = Unit

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        if (::overlays.isInitialized) overlays.relayout()
    }

    override fun onUnbind(intent: Intent?): Boolean {
        shutdown()
        return super.onUnbind(intent)
    }

    override fun onDestroy() {
        shutdown()
        super.onDestroy()
    }

    private fun shutdown() {
        if (!connected) return
        Native.svcStop(this, now())
        connected = false
        handler.removeCallbacksAndMessages(null)
        timers.clear()
        overlays.destroy()
        lastNodes = emptyList()
        held = null
        try { unregisterReceiver(screenOff) } catch (_: IllegalArgumentException) {}
    }

    // ------------------------------------------------------------ Rust → Android

    /** Called by Rust (see `Host` in service.rs). Never throws. */
    @Suppress("unused")
    fun host(op: String, arg: String): String = try {
        when (op) {
            "window" -> dumpWindow(arg)
            "hold" -> { held = arg.toIntOrNull()?.let { lastNodes.getOrNull(it) }; if (held != null) "1" else "" }
            "keep" -> if (keep(arg)) "1" else ""
            "held" -> held?.let { h -> if (h.refresh()) dump(h, h.windowId, MAX_HELD_NODES, MAX_HELD_DEPTH, null) else "" } ?: ""
            "timer" -> { timer(arg); "" }
            "pill" -> { overlays.pill(arg); "" }
            "card" -> { overlays.card(arg); "" }
            "block" -> { overlays.block(arg); "" }
            "notify" -> { Notifications.post(this, arg); "" }
            "cancel_notify" -> { arg.toIntOrNull()?.let { Notifications.cancel(this, it) }; "" }
            "home" -> { performGlobalAction(GLOBAL_ACTION_HOME); "" }
            "open" -> { open(arg); "" }
            "version" -> ServiceStatus.versionCode(this, arg)?.toString() ?: ""
            // Posted: the widget reads the database through Rust, which is busy right now.
            "widget" -> { handler.post { CounterWidget.refresh(this) }; "" }
            else -> ""
        }
    } catch (e: RuntimeException) {
        ""
    }

    /** "name ms": run `Native.svcTimer(name)` after ms; a negative ms cancels. */
    private fun timer(arg: String) {
        val name = arg.substringBefore(' ')
        val ms = arg.substringAfter(' ').toLongOrNull() ?: return
        timers.remove(name)?.let { handler.removeCallbacks(it) }
        if (ms < 0) return
        val r = Runnable {
            timers.remove(name)
            if (connected) Native.svcTimer(this, name, now())
        }
        timers[name] = r
        handler.postDelayed(r, ms)
    }

    private fun open(route: String) {
        startActivity(
            Intent(this, MainActivity::class.java)
                .putExtra(MainActivity.EXTRA_ROUTE, route)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP),
        )
    }

    /**
     * The tracked app's window. rootInActiveWindow can be null or point at
     * another window on some phones (overlays, split screen, OEM launchers),
     * so fall back to the interactive window list.
     */
    private fun rootFor(pkg: String): AccessibilityNodeInfo? {
        rootInActiveWindow?.takeIf { it.packageName?.toString() == pkg }?.let { return it }
        return try {
            windows.firstOrNull {
                it.type == AccessibilityWindowInfo.TYPE_APPLICATION && it.root?.packageName?.toString() == pkg
            }?.root
        } catch (e: RuntimeException) {
            null
        }
    }

    private fun keep(pkg: String): Boolean {
        val h = held ?: return false
        return h.refresh() && h.isVisibleToUser && rootFor(pkg)?.windowId == h.windowId
    }

    private fun dumpWindow(pkg: String): String {
        val root = rootFor(pkg) ?: return ""
        val nodes = ArrayList<AccessibilityNodeInfo>()
        val text = dump(root, root.windowId, MAX_WINDOW_NODES, MAX_WINDOW_DEPTH, nodes)
        lastNodes = nodes
        return text
    }

    /**
     * Breadth-first, one line per node (see `logic/tree.rs`):
     * `hash parent depth flags l t r b childCount rows cols itemRow class viewId`.
     * Structure only: no text, no content description. Invisible nodes are
     * listed but not entered.
     */
    private fun dump(
        root: AccessibilityNodeInfo, windowId: Int, maxNodes: Int, maxDepth: Int,
        keep: MutableList<AccessibilityNodeInfo>?,
    ): String {
        val sb = StringBuilder().append(windowId).append('\n')
        val queue = ArrayDeque<Triple<AccessibilityNodeInfo, Int, Int>>() // node, parent index, depth
        queue.add(Triple(root, -1, 0))
        var index = 0
        val r = Rect()
        while (queue.isNotEmpty() && index < maxNodes) {
            val (n, parent, depth) = queue.removeFirst()
            keep?.add(n)
            n.getBoundsInScreen(r)
            val ci = n.collectionInfo
            val ii = n.collectionItemInfo
            val visible = n.isVisibleToUser
            sb.append(n.hashCode()).append('\t').append(parent).append('\t').append(depth).append('\t')
                .append(flags(n, visible)).append('\t')
                .append(r.left).append('\t').append(r.top).append('\t').append(r.right).append('\t').append(r.bottom).append('\t')
                .append(n.childCount).append('\t')
                .append(ci?.rowCount ?: -1).append('\t').append(ci?.columnCount ?: -1).append('\t')
                .append(ii?.rowIndex ?: -1).append('\t')
                .append(clean(n.className?.toString())).append('\t')
                .append(clean(n.viewIdResourceName)).append('\n')
            val me = index
            index++
            if (!visible || depth >= maxDepth) continue
            for (i in 0 until n.childCount) {
                val c = try { n.getChild(i) } catch (e: RuntimeException) { null } ?: continue
                queue.add(Triple(c, me, depth + 1))
            }
        }
        return sb.toString()
    }

    private fun flags(n: AccessibilityNodeInfo, visible: Boolean): Int {
        var f = 0
        if (visible) f = f or 1
        if (n.isClickable) f = f or 2
        if (n.isScrollable) f = f or 4
        val ids = n.actionList.map { it.id }.toSet()
        if (AccessibilityAction.ACTION_SCROLL_UP.id in ids) f = f or 8
        if (AccessibilityAction.ACTION_SCROLL_DOWN.id in ids) f = f or 16
        if (AccessibilityAction.ACTION_SCROLL_LEFT.id in ids) f = f or 32
        if (AccessibilityAction.ACTION_SCROLL_RIGHT.id in ids) f = f or 64
        if (AccessibilityAction.ACTION_SCROLL_FORWARD.id in ids) f = f or 128
        if (AccessibilityAction.ACTION_SCROLL_BACKWARD.id in ids) f = f or 256
        if (Build.VERSION.SDK_INT >= 29) {
            if (AccessibilityAction.ACTION_PAGE_UP.id in ids) f = f or 512
            if (AccessibilityAction.ACTION_PAGE_DOWN.id in ids) f = f or 1024
            if (AccessibilityAction.ACTION_PAGE_LEFT.id in ids) f = f or 2048
            if (AccessibilityAction.ACTION_PAGE_RIGHT.id in ids) f = f or 4096
        }
        if (n.collectionInfo != null) f = f or 8192
        if (n.collectionItemInfo != null) f = f or 16384
        return f
    }

    /** `id \t l,t,r,b \t ancestors \t description` of a scroll event's source (structure only). */
    private fun describeSource(event: AccessibilityEvent): String {
        val src = try { event.source } catch (e: RuntimeException) { null } ?: return ""
        return try {
            val r = Rect().also { src.getBoundsInScreen(it) }
            val anc = ArrayList<Int>()
            var p = src.parent
            while (p != null && anc.size < PARENT_STEPS) {
                anc.add(p.hashCode())
                p = p.parent
            }
            val desc = (src.className?.toString()?.substringAfterLast('.') ?: "?") +
                (src.viewIdResourceName?.let { " #" + it.substringAfter(":id/") } ?: "") +
                " @" + Integer.toHexString(src.hashCode())
            "${src.hashCode()}\t${r.left},${r.top},${r.right},${r.bottom}\t${anc.joinToString(",")}\t${clean(desc)}"
        } catch (e: RuntimeException) {
            ""
        }
    }

    private fun clean(s: String?): String = s?.replace('\t', ' ')?.replace('\n', ' ') ?: ""

    /** Wall-clock time: stored in the database and used for day keys. */
    private fun now(): Long = System.currentTimeMillis()

    private companion object {
        const val MAX_WINDOW_NODES = 800
        const val MAX_WINDOW_DEPTH = 35
        const val MAX_HELD_NODES = 600
        const val MAX_HELD_DEPTH = 10
        const val PARENT_STEPS = 8

        /** The apps in detectors/v1.json; scroll sources are only read for these. */
        val TRACKED = setOf(
            "com.instagram.android", "com.google.android.youtube", "com.zhiliaoapp.musically",
            "com.ss.android.ugc.trill", "com.facebook.katana", "com.snapchat.android",
        )
    }
}
