package app.tidemark.service

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.PixelFormat
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.provider.Settings
import android.util.TypedValue
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.WindowInsets
import android.view.WindowManager
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import org.json.JSONObject
import kotlin.math.abs
import kotlin.math.roundToInt

/** Overlay colours (dark, the same on any theme so the pill reads on video). */
private object C {
    const val BG = 0xFF111317.toInt()
    const val TEXT = 0xFFFFFFFF.toInt()
    const val MUTED = 0xFFB9BFC9.toInt()
    const val BORDER = 0xFF3A3F48.toInt()
    const val ACCENT = 0xFF6FD3D9.toInt()
    const val ON_ACCENT = 0xFF0E1014.toInt()
    const val INPUT = 0xFF6E7785.toInt()
    const val SCREEN = 0xFF0E1014.toInt()
}

/**
 * The three accessibility-overlay windows: the counter pill, the counter card
 * and the block screen. They only draw what Rust sends (JSON) and report taps
 * back; no "Display over other apps" permission is needed, and they exist
 * only while the service runs.
 */
class Overlays(
    private val context: Context,
    private val onTap: () -> Unit,
    private val onMoved: (Double, Double) -> Unit,
    private val onCard: (String) -> Unit,
    private val onBlock: (String) -> Unit,
) {
    private val wm = context.getSystemService(Context.WINDOW_SERVICE) as WindowManager
    private val dm get() = context.resources.displayMetrics
    private fun dp(v: Float) = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, v, dm)
    private fun dpi(v: Float) = dp(v).roundToInt()
    private fun withAlpha(argb: Int, a: Float) = ((a * 255).roundToInt() shl 24) or (argb and 0x00FFFFFF)
    private fun reducedMotion() =
        Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f

    private fun text(sp: Float, color: Int, bold: Boolean = false) = TextView(context).apply {
        setTextColor(color)
        setTextSize(TypedValue.COMPLEX_UNIT_SP, sp)
        typeface = if (bold) Typeface.DEFAULT_BOLD else Typeface.DEFAULT
        fontFeatureSettings = "tnum"
    }

    private fun button(label: String, primary: Boolean, onClick: () -> Unit) = Button(context).apply {
        text = label
        isAllCaps = false
        minHeight = dpi(48f)
        setTextColor(if (primary) C.ON_ACCENT else C.TEXT)
        background = GradientDrawable().apply {
            cornerRadius = dp(12f)
            if (primary) setColor(C.ACCENT) else { setColor(0); setStroke(dpi(1f), C.INPUT) }
        }
        setOnClickListener { onClick() }
    }

    // ------------------------------------------------------------------ pill

    private val dot = View(context).apply { background = GradientDrawable().apply { shape = GradientDrawable.OVAL } }
    private val label = text(18f, C.TEXT, bold = true).apply { includeFontPadding = false }
    private val timer = text(13f, C.MUTED).apply { includeFontPadding = false; visibility = View.GONE }
    private val pillBg = GradientDrawable()
    private val pill = LinearLayout(context).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        background = pillBg
        elevation = dp(4f)
        alpha = 0f
        addView(dot); addView(label); addView(timer)
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_YES
    }
    private val pillParams = WindowManager.LayoutParams(
        WindowManager.LayoutParams.WRAP_CONTENT, WindowManager.LayoutParams.WRAP_CONTENT,
        WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
        WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL or
            WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN,
        PixelFormat.TRANSLUCENT,
    ).apply { gravity = Gravity.TOP or Gravity.START }
    private var pillAttached = false
    private var pillVisible = false
    private var dragging = false
    private var scale = -1f
    private var opacity = -1
    private var pos: Pair<Float, Float>? = null

    init {
        attachDrag()
        pill.addOnLayoutChangeListener { _, left, _, right, _, oldLeft, _, oldRight, _ ->
            if (right - left != oldRight - oldLeft && !dragging) place()
        }
    }

    /** `{"show", "count", "dot", "timer"?, "scale", "opacity", "x"?, "y"?, "cd"}` */
    fun pill(json: String) {
        val j = JSONObject(json)
        if (!j.optBoolean("show")) { hidePill(); return }
        val s = j.optDouble("scale", 1.0).toFloat()
        val o = j.optInt("opacity", 88)
        if (s != scale || o != opacity) appearance(s, o)
        val count = j.optString("count")
        val changed = label.text?.toString() != count
        label.text = count
        pill.contentDescription = j.optString("cd")
        (dot.background as GradientDrawable).setColor(j.optLong("dot", 0xFF4CCB8A).toInt())
        val t = if (j.isNull("timer")) null else j.optString("timer")
        timer.visibility = if (t != null) View.VISIBLE else View.GONE
        if (t != null) timer.text = t
        val p = if (j.isNull("x") || j.isNull("y")) null else j.optDouble("x").toFloat() to j.optDouble("y").toFloat()
        if (p != pos && !dragging) { pos = p; place() }
        showPill()
        if (changed && !reducedMotion()) {
            label.animate().cancel()
            label.scaleX = 1.12f; label.scaleY = 1.12f
            label.animate().scaleX(1f).scaleY(1f).setDuration(200).start()
        }
    }

    private fun appearance(s: Float, o: Int) {
        scale = s; opacity = o
        label.setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f * s)
        timer.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f * s)
        pill.minimumHeight = dpi(36f * s)
        pill.setPadding(dpi(12f * s), 0, dpi(14f * s), 0)
        dot.layoutParams = LinearLayout.LayoutParams(dpi(8f * s), dpi(8f * s)).apply { marginEnd = dpi(8f) }
        timer.layoutParams = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT,
        ).apply { marginStart = dpi(6f) }
        pillBg.cornerRadius = dp(18f * s)
        pillBg.setColor(withAlpha(C.BG, o / 100f))
        pillBg.setStroke(dpi(1f), C.BORDER)
        place()
    }

    private fun showPill() {
        if (pillVisible) return
        pillVisible = true
        if (!pillAttached) {
            try {
                wm.addView(pill, pillParams)
                pillAttached = true
                pill.post { place() }
            } catch (e: Exception) {
                pillVisible = false
                return
            }
        }
        pill.animate().cancel()
        if (reducedMotion()) { pill.alpha = 1f; pill.translationY = 0f } else {
            pill.translationY = -dp(4f)
            pill.animate().alpha(1f).translationY(0f).setDuration(160).start()
        }
    }

    private fun hidePill() {
        if (!pillVisible) return
        pillVisible = false
        pill.animate().cancel()
        if (reducedMotion()) pill.alpha = 0f else pill.animate().alpha(0f).setDuration(120).start()
    }

    /** Rotation or resize: put the pill back at its saved (or default) place. */
    fun relayout() {
        place()
        dismissCard()
    }

    private fun place() {
        val w = dm.widthPixels
        val h = dm.heightPixels
        val top = safeTop()
        val minY = top + dpi(8f)
        val maxY = (h - dpi(96f)).coerceAtLeast(minY)
        val p = pos
        val free = (w - pillWidth()).coerceAtLeast(0)
        pillParams.x = ((p?.first ?: 0.5f) * free).roundToInt().coerceIn(0, free)
        pillParams.y = if (p == null) (top + dpi(64f)).coerceIn(minY, maxY) else (p.second * h).roundToInt().coerceIn(minY, maxY)
        if (pillAttached) try { wm.updateViewLayout(pill, pillParams) } catch (_: Exception) {}
    }

    private fun safeTop(): Int {
        if (Build.VERSION.SDK_INT >= 30) {
            return wm.currentWindowMetrics.windowInsets.getInsetsIgnoringVisibility(
                WindowInsets.Type.statusBars() or WindowInsets.Type.displayCutout()
            ).top
        }
        @SuppressLint("DiscouragedApi", "InternalInsetResource")
        val id = context.resources.getIdentifier("status_bar_height", "dimen", "android")
        return if (id > 0) context.resources.getDimensionPixelSize(id) else dpi(24f)
    }

    private fun pillWidth() = if (pill.width > 0) pill.width else dpi(72f * (if (scale > 0) scale else 1f))

    // Tap = card. Long-press, then drag; on release snap to left, centre or right.
    @SuppressLint("ClickableViewAccessibility")
    private fun attachDrag() {
        val slop = ViewConfiguration.get(context).scaledTouchSlop
        val longPress = ViewConfiguration.getLongPressTimeout().toLong()
        var downX = 0f; var downY = 0f; var startX = 0; var startY = 0
        var downAt = 0L; var moved = false
        pill.setOnTouchListener { _, e ->
            when (e.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    downX = e.rawX; downY = e.rawY; startX = pillParams.x; startY = pillParams.y
                    downAt = e.eventTime; dragging = false; moved = false
                    true
                }
                MotionEvent.ACTION_MOVE -> {
                    val dx = e.rawX - downX; val dy = e.rawY - downY
                    if (!dragging && e.eventTime - downAt >= longPress) dragging = true
                    if (dragging) {
                        pillParams.x = (startX + dx).roundToInt().coerceIn(0, (dm.widthPixels - pillWidth()).coerceAtLeast(0))
                        pillParams.y = (startY + dy).roundToInt().coerceIn(0, (dm.heightPixels - pill.height).coerceAtLeast(0))
                        if (pillAttached) try { wm.updateViewLayout(pill, pillParams) } catch (_: Exception) {}
                    } else if (abs(dx) > slop || abs(dy) > slop) {
                        moved = true
                        downAt = e.eventTime
                        downX = e.rawX; downY = e.rawY; startX = pillParams.x; startY = pillParams.y
                    }
                    true
                }
                MotionEvent.ACTION_UP -> {
                    if (dragging) {
                        val w = dm.widthPixels
                        val centre = pillParams.x + pillWidth() / 2f
                        val nx = when {
                            centre < w / 3f -> 0f
                            centre > w * 2f / 3f -> 1f
                            else -> 0.5f
                        }
                        val ny = pillParams.y.toFloat() / dm.heightPixels
                        dragging = false
                        pos = nx to ny
                        place()
                        onMoved(nx.toDouble(), ny.toDouble())
                    } else if (!moved && e.eventTime - downAt < longPress) {
                        pill.performClick()
                        onTap()
                    }
                    dragging = false
                    true
                }
                MotionEvent.ACTION_CANCEL -> { dragging = false; true }
                else -> false
            }
        }
    }

    // ------------------------------------------------------------------ card

    private var card: View? = null
    private val autoClose = Runnable { dismissCard() }

    /** `{"show", "session", "today", "pause", "hide", "open", "cd"}`; closes itself after 6 s. */
    fun card(json: String) {
        val j = JSONObject(json)
        dismissCard()
        if (!j.optBoolean("show")) return
        val pad = dpi(16f)
        val view = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad, pad, pad)
            background = GradientDrawable().apply {
                cornerRadius = dp(20f); setColor(C.BG); setStroke(dpi(1f), C.BORDER)
            }
            elevation = dp(8f)
            addView(text(16f, C.TEXT, bold = true).apply { text = j.optString("session") })
            addView(text(14f, C.MUTED).apply { text = j.optString("today") })
            val row = LinearLayout(context).apply { orientation = LinearLayout.HORIZONTAL; setPadding(0, dpi(12f), 0, 0) }
            row.addView(button(j.optString("pause"), false) { dismissCard(); onCard("pause") })
            row.addView(View(context), LinearLayout.LayoutParams(dpi(8f), 1))
            row.addView(button(j.optString("hide"), false) { dismissCard(); onCard("hide") })
            addView(row)
            addView(
                button(j.optString("open"), true) { dismissCard(); onCard("open") },
                LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT)
                    .apply { topMargin = dpi(8f) },
            )
            contentDescription = j.optString("cd")
        }
        val anchor = pillParams.y + (if (pill.height > 0) pill.height else dpi(36f))
        val lp = WindowManager.LayoutParams(
            dpi(300f), WindowManager.LayoutParams.WRAP_CONTENT,
            WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL or
                WindowManager.LayoutParams.FLAG_WATCH_OUTSIDE_TOUCH,
            PixelFormat.TRANSLUCENT,
        ).apply {
            gravity = Gravity.TOP or Gravity.CENTER_HORIZONTAL
            y = anchor + dpi(8f)
        }
        view.setOnTouchListener { v, e ->
            if (e.actionMasked == MotionEvent.ACTION_OUTSIDE) { dismissCard(); true } else { v.performClick(); false }
        }
        try {
            wm.addView(view, lp)
            card = view
            view.postDelayed(autoClose, 6_000)
        } catch (_: Exception) {
        }
    }

    private fun dismissCard() {
        val r = card ?: return
        r.removeCallbacks(autoClose)
        try { wm.removeViewImmediate(r) } catch (_: Exception) {}
        card = null
    }

    // ----------------------------------------------------------------- block

    private var block: View? = null

    /** `{"show", "used", "title", "body", "close", "breathe", "snooze"|null}`; swallows touches. */
    fun block(json: String) {
        val j = JSONObject(json)
        dismissBlock()
        if (!j.optBoolean("show")) return
        dismissCard()
        val pad = dpi(24f)
        val full = LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT)
            .apply { topMargin = dpi(12f) }
        val title = j.optString("title")
        val view = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER
            setPadding(pad, pad, pad, pad)
            setBackgroundColor(withAlpha(C.SCREEN, 0.96f))
            addView(text(56f, C.TEXT, bold = true).apply { text = j.optLong("used").toString(); gravity = Gravity.CENTER })
            addView(text(22f, C.TEXT, bold = true).apply {
                text = title; gravity = Gravity.CENTER; setPadding(0, dpi(8f), 0, dpi(8f))
            })
            addView(text(16f, C.MUTED).apply { text = j.optString("body"); gravity = Gravity.CENTER })
            addView(button(j.optString("close"), true) { onBlock("close") }, full)
            addView(button(j.optString("breathe"), false) { onBlock("breathe") }, LinearLayout.LayoutParams(full))
            if (!j.isNull("snooze") && j.has("snooze")) {
                addView(button(j.optString("snooze"), false) { onBlock("snooze") }, LinearLayout.LayoutParams(full))
            }
            isClickable = true
            contentDescription = title
        }
        val lp = WindowManager.LayoutParams(
            WindowManager.LayoutParams.MATCH_PARENT, WindowManager.LayoutParams.MATCH_PARENT,
            WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN,
            PixelFormat.TRANSLUCENT,
        )
        try {
            wm.addView(view, lp)
            block = view
            @Suppress("DEPRECATION")
            view.announceForAccessibility(title)
        } catch (_: Exception) {
        }
    }

    private fun dismissBlock() {
        val r = block ?: return
        try { wm.removeViewImmediate(r) } catch (_: Exception) {}
        block = null
    }

    fun destroy() {
        dismissCard()
        dismissBlock()
        pillVisible = false
        if (pillAttached) {
            try { wm.removeViewImmediate(pill) } catch (_: Exception) {}
            pillAttached = false
        }
    }
}
