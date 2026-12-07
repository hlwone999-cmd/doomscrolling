package app.tidemark

/**
 * The Rust library (`libtidemark.so`). Everything the app decides, counts,
 * stores and shows lives there; Kotlin only owns what Android hands to Java
 * code (the accessibility service, overlay windows, notifications, jobs).
 *
 * `host` is an object with a method `host(op: String, arg: String): String`
 * that Rust calls back into (see service/ReelService.kt and JobHost).
 */
object Native {
    init {
        System.loadLibrary("tidemark")
    }

    @JvmStatic external fun init(filesDir: String, dbPath: String, locale: String)

    @JvmStatic external fun svcConnected(host: Any, now: Long)
    @JvmStatic external fun svcEvent(host: Any, type: Int, pkg: String, now: Long)
    @JvmStatic external fun svcScroll(
        host: Any, pkg: String, source: String, from: Int, to: Int, count: Int, scrollY: Int, dy: Int, dx: Int, now: Long,
    )
    @JvmStatic external fun svcTimer(host: Any, name: String, now: Long)
    @JvmStatic external fun svcScreenOff(host: Any, now: Long)
    @JvmStatic external fun svcOverlayTap(host: Any, now: Long)
    @JvmStatic external fun svcOverlayMoved(host: Any, x: Double, y: Double)
    @JvmStatic external fun svcCard(host: Any, action: String, now: Long)
    @JvmStatic external fun svcBlock(host: Any, action: String, now: Long)
    @JvmStatic external fun svcStop(host: Any, now: Long)

    @JvmStatic external fun runJob(host: Any, name: String, serviceOn: Boolean, now: Long)
    @JvmStatic external fun jobPlan(now: Long): String
    @JvmStatic external fun widgetData(serviceOn: Boolean, now: Long): String
    @JvmStatic external fun channels(): String
}
