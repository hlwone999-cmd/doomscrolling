//! Android entry points.
//!
//! * `Java_app_tidemark_Native_*`: the counting service, background jobs and
//!   the widget, called from the app's Kotlin shim in the main process.
//! * `start_app`: tao/wry bindings; the app's screens (Transcendence) run in
//!   the ":ui" process inside `MainActivity` (a `WryActivity`).

use crate::db::Db;
use crate::service::{Host, ScrollEvent, Service};
use crate::{diag, jobs, strings};
use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
use jni::sys::{jboolean, jdouble, jint, jlong, jstring, JNI_TRUE};
use jni::{JNIEnv, JavaVM};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

struct State {
    db_path: PathBuf,
    service: Option<Service>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn jstr(env: &mut JNIEnv, s: &JString) -> String {
    env.get_string(s).map(|s| s.into()).unwrap_or_default()
}

fn out(env: &mut JNIEnv, s: &str) -> jstring {
    env.new_string(s).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
}

/// Never let a Rust panic cross into Java: log it and carry on.
fn guard<T>(what: &str, default: T, f: impl FnOnce() -> T) -> T {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(v) => v,
        Err(e) => {
            let msg = e
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "unknown".into());
            diag::log(&format!("internal error in {what}: {msg}"));
            default
        }
    }
}

/// The Kotlin side of [`Host`]: `fun host(op: String, arg: String): String` on the given object.
struct JniHost<'a, 'l> {
    env: &'a mut JNIEnv<'l>,
    obj: &'a JObject<'l>,
}

impl Host for JniHost<'_, '_> {
    fn call(&mut self, op: &str, arg: &str) -> String {
        let obj = self.obj;
        let r = self.env.with_local_frame(8, |env| -> jni::errors::Result<String> {
            let o = env.new_string(op)?;
            let a = env.new_string(arg)?;
            let v = env
                .call_method(obj, "host", "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;", &[JValue::from(&o), JValue::from(&a)])?
                .l()?;
            if v.is_null() {
                return Ok(String::new());
            }
            let s = JString::from(v);
            let text: String = env.get_string(&s)?.into();
            Ok(text)
        });
        match r {
            Ok(s) => s,
            Err(e) => {
                if self.env.exception_check().unwrap_or(false) {
                    let _ = self.env.exception_clear();
                }
                diag::log(&format!("host call {op} failed: {e}"));
                String::new()
            }
        }
    }
}

fn with_service<'l>(env: &mut JNIEnv<'l>, host: &JObject<'l>, what: &str, f: impl FnOnce(&mut Service, &mut dyn Host)) {
    guard(what, (), || {
        let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let Some(state) = st.as_mut() else { return };
        if state.service.is_none() {
            match Db::open(&state.db_path) {
                Ok(db) => state.service = Some(Service::new(db)),
                Err(e) => {
                    diag::log(&format!("database open failed: {e}"));
                    return;
                }
            }
        }
        let svc = state.service.as_mut().unwrap();
        let mut h = JniHost { env, obj: host };
        f(svc, &mut h);
    })
}

fn open_db() -> Option<Db> {
    let path = STATE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|s| s.db_path.clone())?;
    Db::open(&path).map_err(|e| diag::log(&format!("database open failed: {e}"))).ok()
}

#[no_mangle]
pub extern "system" fn Java_app_tidemark_Native_init<'l>(mut env: JNIEnv<'l>, _c: JClass<'l>, files_dir: JString<'l>, db_path: JString<'l>, locale: JString<'l>) {
    let files = jstr(&mut env, &files_dir);
    let db = jstr(&mut env, &db_path);
    let loc = jstr(&mut env, &locale);
    guard("init", (), || {
        strings::set_locale(&loc);
        diag::set_dir(PathBuf::from(files));
        let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if st.is_none() {
            *st = Some(State { db_path: PathBuf::from(db), service: None });
        }
    });
}

#[no_mangle]
pub extern "system" fn Java_app_tidemark_Native_svcConnected<'l>(mut env: JNIEnv<'l>, _c: JClass<'l>, host: JObject<'l>, now: jlong) {
    with_service(&mut env, &host, "connect", |s, h| s.on_connected(h, now));
}

#[no_mangle]
pub extern "system" fn Java_app_tidemark_Native_svcEvent<'l>(mut env: JNIEnv<'l>, _c: JClass<'l>, host: JObject<'l>, kind: jint, pkg: JString<'l>, now: jlong) {
    let pkg = jstr(&mut env, &pkg);
    with_service(&mut env, &host, "event", |s, h| s.on_event(h, kind, &pkg, now));
}

#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_app_tidemark_Native_svcScroll<'l>(
    mut env: JNIEnv<'l>,
    _c: JClass<'l>,
    host: JObject<'l>,
    pkg: JString<'l>,
    source: JString<'l>,
    from: jint,
    to: jint,
    count: jint,
    scroll_y: jint,
    dy: jint,
    dx: jint,
    now: jlong,
) {
    let pkg = jstr(&mut env, &pkg);
    let src = jstr(&mut env, &source);
    let ev = ScrollEvent {
        source: ScrollEvent::parse_source(&src),
        from_index: from,
        to_index: to,
        item_count: count,
        scroll_y,
        dy,
        dx,
    };
    with_service(&mut env, &host, "scroll", |s, h| s.on_scroll(h, &pkg, ev, now));
}

#[no_mangle]
pub extern "system" fn Java_app_tidemark_Native_svcTimer<'l>(mut env: JNIEnv<'l>, _c: JClass<'l>, host: JObject<'l>, name: JString<'l>, now: jlong) {
    let name = jstr(&mut env, &name);
    with_service(&mut env, &host, "timer", |s, h| s.on_timer(h, &name, now));
}

#[no_mangle]
pub extern "system" fn Java_app_tidemark_Native_svcScreenOff<'l>(mut env: JNIEnv<'l>, _c: JClass<'l>, host: JObject<'l>, now: jlong) {
    with_service(&mut env, &host, "screen off", |s, h| s.on_screen_off(h, now));
}

#[no_mangle]
pub extern "system" fn Java_app_tidemark_Native_svcOverlayTap<'l>(mut env: JNIEnv<'l>, _c: JClass<'l>, host: JObject<'l>, now: jlong) {
    with_service(&mut env, &host, "overlay tap", |s, h| s.on_overlay_tap(h, now));
}

#[no_mangle]
pub extern "system" fn Java_app_tidemark_Native_svcOverlayMoved<'l>(mut env: JNIEnv<'l>, _c: JClass<'l>, host: JObject<'l>, x: jdouble, y: jdouble) {
    with_service(&mut env, &host, "overlay moved", |s, _| s.on_overlay_moved(x, y));
}

#[no_mangle]
pub extern "system" fn Java_app_tidemark_Native_svcCard<'l>(mut env: JNIEnv<'l>, _c: JClass<'l>, host: JObject<'l>, action: JString<'l>, now: jlong) {
    let a = jstr(&mut env, &action);
    with_service(&mut env, &host, "card", |s, h| s.on_card_action(h, &a, now));
}

#[no_mangle]
pub extern "system" fn Java_app_tidemark_Native_svcBlock<'l>(mut env: JNIEnv<'l>, _c: JClass<'l>, host: JObject<'l>, action: JString<'l>, now: jlong) {
    let a = jstr(&mut env, &action);
    with_service(&mut env, &host, "block", |s, h| s.on_block_action(h, &a, now));
}

#[no_mangle]
pub extern "system" fn Java_app_tidemark_Native_svcStop<'l>(mut env: JNIEnv<'l>, _c: JClass<'l>, host: JObject<'l>, now: jlong) {
    with_service(&mut env, &host, "stop", |s, h| s.on_stop(h, now));
    if let Some(st) = STATE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        st.service = None;
    }
}

#[no_mangle]
pub extern "system" fn Java_app_tidemark_Native_runJob<'l>(mut env: JNIEnv<'l>, _c: JClass<'l>, host: JObject<'l>, name: JString<'l>, service_on: jboolean, now: jlong) {
    let name = jstr(&mut env, &name);
    guard("job", (), || {
        let Some(db) = open_db() else { return };
        let mut h = JniHost { env: &mut env, obj: &host };
        jobs::run(&db, &mut h, &name, service_on == JNI_TRUE, now);
    });
}

#[no_mangle]
pub extern "system" fn Java_app_tidemark_Native_jobPlan<'l>(mut env: JNIEnv<'l>, _c: JClass<'l>, now: jlong) -> jstring {
    let s = guard("plan", String::new(), || open_db().map(|db| jobs::plan(&db, now)).unwrap_or_default());
    out(&mut env, &s)
}

#[no_mangle]
pub extern "system" fn Java_app_tidemark_Native_widgetData<'l>(mut env: JNIEnv<'l>, _c: JClass<'l>, service_on: jboolean, now: jlong) -> jstring {
    let s = guard("widget", String::new(), || open_db().map(|db| jobs::widget_data(&db, service_on == JNI_TRUE, now)).unwrap_or_default());
    out(&mut env, &s)
}

#[no_mangle]
pub extern "system" fn Java_app_tidemark_Native_channels<'l>(mut env: JNIEnv<'l>, _c: JClass<'l>) -> jstring {
    let s = guard("channels", String::new(), jobs::channels);
    out(&mut env, &s)
}

// ---------------------------------------------------------------- the app's screens

struct UiBridge {
    vm: JavaVM,
    class: GlobalRef,
}

static BRIDGE: OnceLock<UiBridge> = OnceLock::new();

/// Find `app.tidemark.Bridge` through the application's class loader (a native
/// thread's FindClass only sees system classes).
fn load_bridge() -> jni::errors::Result<UiBridge> {
    let ctx = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }?;
    let mut env = vm.attach_current_thread_permanently()?;
    let app = unsafe { JObject::from_raw(ctx.context().cast()) };
    let loader = env.call_method(&app, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?.l()?;
    let name = env.new_string("app.tidemark.Bridge")?;
    let class = env.call_method(&loader, "loadClass", "(Ljava/lang/String;)Ljava/lang/Class;", &[JValue::from(&name)])?.l()?;
    let class = env.new_global_ref(class)?;
    Ok(UiBridge { vm, class })
}

fn bridge_call(op: &str, arg: &str) -> String {
    let Some(b) = BRIDGE.get() else { return String::new() };
    let Ok(mut env) = b.vm.attach_current_thread_permanently() else { return String::new() };
    let r = env.with_local_frame(8, |env| -> jni::errors::Result<String> {
        let class = unsafe { JClass::from_raw(b.class.as_obj().as_raw()) };
        let o = env.new_string(op)?;
        let a = env.new_string(arg)?;
        let v = env
            .call_static_method(&class, "call", "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;", &[JValue::from(&o), JValue::from(&a)])?
            .l()?;
        if v.is_null() {
            return Ok(String::new());
        }
        let s = JString::from(v);
        let text: String = env.get_string(&s)?.into();
        Ok(text)
    });
    match r {
        Ok(s) => s,
        Err(_) => {
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_clear();
            }
            String::new()
        }
    }
}

fn ui_main() {
    let bridge = match load_bridge() {
        Ok(b) => b,
        Err(e) => {
            eprintln!("tidemark: bridge unavailable: {e}");
            return;
        }
    };
    let _ = BRIDGE.set(bridge);
    #[derive(serde::Deserialize, Default)]
    #[serde(default)]
    struct Paths {
        db: String,
        files: String,
        locale: String,
    }
    let p: Paths = serde_json::from_str(&bridge_call("paths", "")).unwrap_or_default();
    strings::set_locale(&p.locale);
    diag::set_dir(PathBuf::from(&p.files));
    crate::ui::set_platform(bridge_call);
    let db = if p.db.is_empty() { PathBuf::from("/data/data/app.tidemark/databases/tidemark.db") } else { PathBuf::from(p.db) };
    crate::ui::launch(db);
}

fn _start_app() {
    if let Err(e) = catch_unwind(ui_main) {
        let msg = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
        diag::log(&format!("app screens stopped: {msg}"));
    }
}

#[no_mangle]
#[inline(never)]
pub extern "C" fn start_app() {
    tao::android_binding!(app, tidemark, Rust, wry::android_setup, _start_app, tao);
    wry::android_binding!(app, tidemark, wry);
}
