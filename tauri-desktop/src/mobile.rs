//! Android oynatma köprüsü: Rust çekirdeği ↔ Kotlin Media3 (JNI).
//!
//! Rust, komutları `PlayerBridge.command(...)` statik metoduna JSON olarak
//! yollar. Kotlin, konum/bitiş olaylarını `nativeEvent(...)` ile geri bildirir.
//!
//! ÖNEMLİ: Rust iş parçacıkları JVM'e `AttachCurrentThread` ile bağlanır. Böyle
//! bir iş parçacığında `FindClass` uygulama sınıflarını bulamaz
//! (`ClassNotFoundException: com.flux.music.desktop.PlayerBridge`, cihaz
//! günlüğünde görülen çökme). Bu yüzden sınıf referansı, Java ana iş
//! parçacığında `PlayerBridge.init` → `nativeInit` ile bir kez alınır ve global
//! referans olarak saklanır.
#![cfg(target_os = "android")]

use crate::mpv::MpvPlayer;
use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
use jni::JNIEnv;
use std::sync::{Arc, Mutex, OnceLock, Weak};

static PLAYER: OnceLock<Mutex<Weak<MpvPlayer>>> = OnceLock::new();
static APP: OnceLock<Mutex<Weak<crate::ctx::App>>> = OnceLock::new();
static BRIDGE: OnceLock<GlobalRef> = OnceLock::new();

fn slot() -> &'static Mutex<Weak<MpvPlayer>> {
    PLAYER.get_or_init(|| Mutex::new(Weak::new()))
}

fn app_slot() -> &'static Mutex<Weak<crate::ctx::App>> {
    APP.get_or_init(|| Mutex::new(Weak::new()))
}

pub fn bind(p: &Arc<MpvPlayer>) {
    if let Ok(mut s) = slot().lock() {
        *s = Arc::downgrade(p);
    }
}

pub fn bind_app(a: &Arc<crate::ctx::App>) {
    if let Ok(mut s) = app_slot().lock() {
        *s = Arc::downgrade(a);
    }
}

fn app() -> Option<Arc<crate::ctx::App>> {
    app_slot().lock().ok().and_then(|s| s.upgrade())
}

fn player() -> Option<Arc<MpvPlayer>> {
    slot().lock().ok().and_then(|s| s.upgrade())
}

/// Bekleyen JNI istisnasını temizle. Temizlenmezse iş parçacığı ölür ve
/// uygulama kapanır (cihazda görülen çökme).
fn clear(env: &mut JNIEnv) {
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
}

/// Önbelleğe alınmış sınıf referansı yoksa, geçerli (Java) iş parçacığında al.
fn cache_class(env: &mut JNIEnv) -> bool {
    if BRIDGE.get().is_some() {
        return true;
    }
    let ok = match env.find_class("com/flux/music/desktop/PlayerBridge") {
        Ok(c) => match env.new_global_ref(c) {
            Ok(g) => BRIDGE.set(g).is_ok(),
            Err(_) => false,
        },
        Err(_) => false,
    };
    clear(env);
    ok || BRIDGE.get().is_some()
}

fn bridge<'a>(env: &mut JNIEnv<'a>) -> Option<JClass<'a>> {
    if !cache_class(env) {
        return None;
    }
    let g = BRIDGE.get()?;
    env.new_local_ref(g.as_obj()).ok().map(JClass::from)
}

fn vm() -> Option<jni::JavaVM> {
    let ctx = ndk_context::android_context();
    unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.ok()
}

/// Geçerli Rust iş parçacığını JVM'e bağlar (koruma bırakılınca ayrılır).
fn attach(vm: &jni::JavaVM) -> Option<jni::AttachGuard<'_>> {
    vm.attach_current_thread().ok()
}

/// Kotlin `PlayerBridge.init` içinden çağrılır: sınıfı Java iş parçacığında
/// çözer ve saklar. Böylece Rust iş parçacıkları sınıfı bulabilir.
#[no_mangle]
pub extern "system" fn Java_com_flux_music_desktop_PlayerBridge_nativeInit(
    mut env: JNIEnv,
    _class: JClass,
) {
    cache_class(&mut env);
}

/// Kotlin giriş penceresini açar (youtube | soundcloud).
pub fn open_login(service: &str) {
    let Some(vm) = vm() else { return };
    let Some(mut guard) = attach(&vm) else { return };
    let env = &mut *guard;
    let Some(class) = bridge(env) else {
        return;
    };
    let Ok(arg) = env.new_string(service) else {
        clear(env);
        return;
    };
    let r = env.call_static_method(
        class,
        "openLogin",
        "(Ljava/lang/String;)V",
        &[JValue::Object(&arg)],
    );
    if r.is_err() {
        clear(env);
    }
}

fn call(env: &mut JNIEnv, class: &JClass, method: &str, arg: &str) -> Option<String> {
    let text = env.new_string(arg).ok()?;
    let res = env.call_static_method(
        class,
        method,
        "(Ljava/lang/String;)Ljava/lang/String;",
        &[JValue::Object(&text)],
    );
    let obj = match res {
        Ok(v) => v.l().ok()?,
        Err(_) => {
            clear(env);
            return None;
        }
    };
    if obj.is_null() {
        return None;
    }
    let out = env.get_string(&JString::from(obj)).ok().map(|s| s.into());
    clear(env);
    out
}

pub fn command(v: &serde_json::Value) {
    let text = v.to_string();
    let Some(vm) = vm() else { return };
    let Some(mut guard) = attach(&vm) else { return };
    let env = &mut *guard;
    let Some(class) = bridge(env) else {
        return;
    };
    let Ok(arg) = env.new_string(&text) else {
        clear(env);
        return;
    };
    if env
        .call_static_method(
            class,
            "command",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&arg)],
        )
        .is_err()
    {
        clear(env);
    }
}

/// Çıkışta giriş penceresinin çerezlerini siler.
pub fn clear_cookies() {
    let Some(vm) = vm() else { return };
    let Some(mut guard) = attach(&vm) else { return };
    let env = &mut *guard;
    let Some(class) = bridge(env) else {
        return;
    };
    if env
        .call_static_method(class, "clearLoginCookies", "()V", &[])
        .is_err()
    {
        clear(env);
    }
}

pub fn warm_restored(id: &str) -> Option<String> {
    let vm = vm()?;
    let mut guard = attach(&vm)?;
    let env = &mut *guard;
    let class = bridge(env)?;
    call(env, &class, "warmRestored", id)
}

pub fn warm_visible(ids: &str) -> Option<String> {
    let vm = vm()?;
    let mut guard = attach(&vm)?;
    let env = &mut *guard;
    let class = bridge(env)?;
    call(env, &class, "warmVisible", ids)
}

pub fn resolve_yt(video_id: &str) -> Option<String> {
    resolve_playback(video_id).filter(|value| value != "LOGIN_REQUIRED")
}

pub fn resolve_playback(video_id: &str) -> Option<String> {
    let vm = vm()?;
    let mut guard = attach(&vm)?;
    let env = &mut *guard;
    let class = bridge(env)?;
    call(env, &class, "resolveYt", video_id)
}

/// Video isteği: kalite yüksekliğiyle YouTube medya çözümleme (JSON yanıt).
pub fn resolve_yt_media(video_id: &str, video: bool, height: u32) -> Option<String> {
    let vm = vm()?;
    let mut guard = attach(&vm)?;
    let env = &mut *guard;
    let class = bridge(env)?;
    let req = serde_json::json!({"id": video_id, "video": video, "height": height}).to_string();
    call(env, &class, "resolveYtMedia", &req)
}

/// Video yüzeyi dikdörtgenini Kotlin tarafına iletir (CSS piksel + dpr).
pub fn set_video_rect(visible: bool, x: i32, y: i32, w: i32, h: i32, dpr: f64) {
    let Some(vm) = vm() else { return };
    let Some(mut guard) = attach(&vm) else { return };
    let env = &mut *guard;
    let Some(class) = bridge(env) else { return };
    let text = serde_json::json!({
        "visible": visible, "x": x, "y": y, "w": w, "h": h, "dpr": dpr
    })
    .to_string();
    let Ok(arg) = env.new_string(text) else {
        clear(env);
        return;
    };
    if env
        .call_static_method(class, "setVideoRect", "(Ljava/lang/String;)V", &[JValue::Object(&arg)])
        .is_err()
    {
        clear(env);
    }
}

pub fn search_yt(q: &str) -> Option<String> {
    let vm = vm()?;
    let mut guard = attach(&vm)?;
    let env = &mut *guard;
    let class = bridge(env)?;
    call(env, &class, "searchYt", q)
}

/// Android bildirimi (Toast). Java ana iş parçacığına gönderilir.
fn toast(msg: &str) {
    let Some(vm) = vm() else { return };
    let Some(mut guard) = attach(&vm) else { return };
    let env = &mut *guard;
    let Some(class) = bridge(env) else {
        return;
    };
    let Ok(arg) = env.new_string(msg) else {
        clear(env);
        return;
    };
    if env
        .call_static_method(
            class,
            "toast",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&arg)],
        )
        .is_err()
    {
        clear(env);
    }
}

fn handle_event(text: &str) {
    let v: serde_json::Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(_) => return,
    };
    let Some(p) = player() else {
        return;
    };
    let load = v.get("load").and_then(serde_json::Value::as_i64).unwrap_or(-1);
    let event = v.get("event").and_then(|x| x.as_str()).unwrap_or("");
    if matches!(event, "state" | "player-state" | "status" | "player-error" | "end-file") && !p.accepts_event(load) {
        return;
    }
    match event {
        "status" => p.mobile_status(
            v.get("pos").and_then(|x| x.as_i64()).unwrap_or(0),
            v.get("dur").and_then(|x| x.as_i64()).unwrap_or(0),
            v.get("playing").and_then(|x| x.as_bool()).unwrap_or(false),
        ),
        "state" => {
            let playing = v.get("data").and_then(|x| x.as_bool()).unwrap_or(false);
            p.mobile_status(p.position_ms(), p.duration_ms(), playing);
        }
        "end-file" => p.mobile_ended(),
        "advanced" => p.mobile_advanced(
            v.get("id").and_then(|x| x.as_str()).unwrap_or(""),
        ),
        "network-ready" => { crate::spawn(async move {
            crate::net::probe_once().await;
            p.retry_network();
        }); },
        "player-error" => p.mobile_error(
            load,
            v["code"].as_u64().unwrap_or(0),
            v["expired"].as_bool().unwrap_or(false),
            v["pos"].as_i64().unwrap_or(-1),
            v["io"].as_bool().unwrap_or(false),
        ),
        "player-state" => {
            let st = v.get("state").and_then(|x| x.as_str()).unwrap_or("");
            let dur = v.get("dur").and_then(|x| x.as_i64()).unwrap_or(0);
            println!("FLUX player durumu: {st} (süre {dur} ms)");
            if st == "ready" {
                p.mobile_ready(
                    v.get("pos").and_then(|x| x.as_i64()).unwrap_or(0),
                    dur,
                );
            }
        }
        "next-request" => p.next(),
        "prev-request" => p.prev(),
        "login-error" => {
            let why = v
                .get("message")
                .and_then(|x| x.as_str())
                .unwrap_or("Giriş yapılamadı")
                .to_string();
            p.app().log.add("ERR", &format!("giriş: {why}"));
            toast(&why);
        }
        "login" => {
            let service = v
                .get("service")
                .and_then(|x| x.as_str())
                .unwrap_or("youtube")
                .to_string();
            let cookie = v
                .get("cookie")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            if cookie.is_empty() {
                return;
            }
            if let Some(app) = app() {
                tauri::async_runtime::spawn(async move {
                    let r = if service == "soundcloud" {
                        app.sc.save_verified(&app, &cookie).await
                    } else {
                        crate::ytmusic::login(&app, &cookie).await
                    };
                    if let Err(e) = r {
                        app.log.add("ERR", &format!("giriş: {e}"));
                        toast(&format!("Giriş yapılamadı: {e}"));
                    } else {
                        let name = if service == "soundcloud" { "SoundCloud" } else { "YouTube" };
                        toast(&format!("{name} girişi tamam"));
                    }
                });
            }
        }
        _ => {}
    }
}

/// Kotlin'den gelen olay (JNI). Adı Kotlin'deki `external fun nativeEvent` ile eşleşir.
#[no_mangle]
pub extern "system" fn Java_com_flux_music_desktop_PlayerBridge_nativeEvent(
    mut env: JNIEnv,
    _class: JClass,
    json: JString,
) {
    let text: String = match env.get_string(&json) {
        Ok(s) => s.into(),
        Err(_) => {
            clear(&mut env);
            return;
        }
    };
    clear(&mut env);
    // JNI çağrısı burada biter; iş mantığı istisna sınırının dışında çalışır.
    handle_event(&text);
}

#[allow(dead_code)]
fn _unused(_: JObject) {}
