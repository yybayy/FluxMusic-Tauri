// YouTube Music / YouTube: InnerTube (WEB_REMIX) ile gezinme, yt-dlp ile akış çözümü.
// Kotlin YtAccount + Yt modüllerinin Rust karşılığı (tek dosya).
use crate::ctx::App;
use crate::extract;
use crate::library::{PlaylistRow, Song};
use crate::net;
use crate::thumbs::{fix_thumb, upscale, video_thumb};
use crate::util::now_ms;
use serde_json::{json, Map, Value};
use sha1::{Digest, Sha1};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const ORIGIN: &str = "https://music.youtube.com";
const FALLBACK_VERSION: &str = "1.20251110.01.00";

#[derive(Clone)]
pub struct PageConfig {
    pub version: String,
    pub auth_user: String,
    pub page_id: Option<String>,
}

impl Default for PageConfig {
    fn default() -> Self {
        PageConfig {
            version: FALLBACK_VERSION.into(),
            auth_user: "0".into(),
            page_id: None,
        }
    }
}

/// Hesap oturumu (Kotlin YtAccount nesne durumu).
pub struct Account {
    pub cookie: Mutex<String>,
    pub verified: Mutex<Option<String>>,
    pub page_config: Mutex<Option<PageConfig>>,
    pub page_config_key: Mutex<String>,
    pub restored: Mutex<bool>,
    /// Oturum uygulama açılışında çerezden geri yüklendiyse true (gerçek giriş değil).
    /// Arayüz bunu görürse açılışta tüm kitaplığı gereksiz yere yeniden eşitlemez.
    pub auto: Mutex<bool>,
    pub ready: std::sync::atomic::AtomicBool,
    pub rev: std::sync::atomic::AtomicI64,
    pub syncing: Mutex<String>,
}

impl Account {
    pub fn new() -> Self {
        Account {
            cookie: Mutex::new(String::new()),
            verified: Mutex::new(None),
            page_config: Mutex::new(None),
            page_config_key: Mutex::new(String::new()),
            restored: Mutex::new(false),
            auto: Mutex::new(false),
            ready: std::sync::atomic::AtomicBool::new(false),
            rev: std::sync::atomic::AtomicI64::new(0),
            syncing: Mutex::new(String::new()),
        }
    }
    pub fn rev(&self) -> i64 {
        self.rev.load(std::sync::atomic::Ordering::SeqCst)
    }
    pub fn syncing(&self) -> String {
        self.syncing.lock().unwrap().clone()
    }
    pub fn logged_in(&self) -> bool {
        let c = self.cookie.lock().unwrap().clone();
        if sapisid(&c).is_none() {
            return false;
        }
        *self.verified.lock().unwrap() == Some(c)
    }
}

impl Default for Account {
    fn default() -> Self {
        Self::new()
    }
}

// ---- çerez yardımcıları ----

pub fn cookie_parts(c: &str) -> Vec<&str> {
    c.split(';')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn sapisid(c: &str) -> Option<String> {
    for p in cookie_parts(c) {
        if let Some(v) = p.strip_prefix("SAPISID=") {
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
        if let Some(v) = p.strip_prefix("__Secure-3PAPISID=") {
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

fn cookie_val(c: &str, name: &str) -> Option<String> {
    let key = format!("{name}=");
    for p in cookie_parts(c) {
        if let Some(v) = p.strip_prefix(&key) {
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

fn sha1_hex(s: &str) -> String {
    let mut h = Sha1::new();
    h.update(s.as_bytes());
    hex::encode(h.finalize())
}

/// SAPISIDHASH + 1P/3P karşılıkları.
fn auth_header(c: &str) -> Option<String> {
    let id = sapisid(c)?;
    let ts = now_ms() / 1000;
    let h = |v: &str| format!("{ts}_{}", sha1_hex(&format!("{ts} {v} {ORIGIN}")));
    let mut parts = vec![format!("SAPISIDHASH {}", h(&id))];
    if let Some(v) = cookie_val(c, "__Secure-1PAPISID") {
        parts.push(format!("SAPISID1PHASH {}", h(&v)));
    }
    if let Some(v) = cookie_val(c, "__Secure-3PAPISID") {
        parts.push(format!("SAPISID3PHASH {}", h(&v)));
    }
    Some(parts.join(" "))
}

// ---- JSON gezinme (Kotlin findAll/first/text/lastThumb) ----

pub fn find_all(node: &Value, key: &str, out: &mut Vec<Value>) {
    match node {
        Value::Object(m) => {
            for (k, v) in m {
                if k == key {
                    if v.is_object() {
                        out.push(v.clone());
                    }
                }
                find_all(v, key, out);
            }
        }
        Value::Array(a) => {
            for v in a {
                find_all(v, key, out);
            }
        }
        _ => {}
    }
}

pub fn all(node: &Value, key: &str) -> Vec<Value> {
    let mut v = Vec::new();
    find_all(node, key, &mut v);
    v
}

pub fn first(node: &Value, key: &str) -> Option<Value> {
    match node {
        Value::Object(m) => {
            for (k, v) in m {
                if k == key && v.is_object() {
                    return Some(v.clone());
                }
                if let Some(f) = first(v, key) {
                    return Some(f);
                }
            }
            None
        }
        Value::Array(a) => {
            for v in a {
                if let Some(f) = first(v, key) {
                    return Some(f);
                }
            }
            None
        }
        _ => None,
    }
}

pub fn text(o: Option<&Value>) -> String {
    let o = match o {
        Some(o) => o,
        None => return String::new(),
    };
    if let Some(runs) = o.get("runs").and_then(|v| v.as_array()) {
        return runs
            .iter()
            .map(|r| r.get("text").and_then(|x| x.as_str()).unwrap_or(""))
            .collect::<String>();
    }
    o.get("simpleText")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string()
}

fn first_thumbs(node: &Value) -> Option<Vec<Value>> {
    match node {
        Value::Object(m) => {
            for (k, v) in m {
                if k == "thumbnails" {
                    if let Some(a) = v.as_array() {
                        if !a.is_empty() {
                            return Some(a.clone());
                        }
                    }
                }
                if let Some(t) = first_thumbs(v) {
                    return Some(t);
                }
            }
            None
        }
        Value::Array(a) => a.iter().find_map(first_thumbs),
        _ => None,
    }
}

/// YouTube Music video tipi: "video" (resmi klip / canlı performans) oynatılabilir video sayılır.
#[cfg(target_os = "android")]
fn is_music_video(r: &Value) -> bool {
    let id = r.pointer("/playlistItemData/videoId").or_else(|| r.get("videoId"))
        .or_else(|| r.pointer("/navigationEndpoint/watchEndpoint/videoId"))
        .and_then(Value::as_str);
    fn kind(v: &Value, id: Option<&str>, depth: u8) -> Option<bool> {
        if depth > 16 { return None; }
        if let Some(other) = v.get("videoId").and_then(Value::as_str) {
            if id.is_some_and(|target| target != other) { return None; }
        }
        if let Some(t) = v.get("musicVideoType").and_then(Value::as_str) {
            return Some(matches!(t, "MUSIC_VIDEO_TYPE_OMV" | "MUSIC_VIDEO_TYPE_UGC"
                | "OMV" | "UGC" | "MUSIC_VIDEO_TYPE_USER_GENERATED_CONTENT"));
        }
        match v {
            Value::Object(m) => m.values().find_map(|x| kind(x, id, depth + 1)),
            Value::Array(a) => a.iter().find_map(|x| kind(x, id, depth + 1)),
            _ => None,
        }
    }
    kind(r, id, 0).unwrap_or(false)
}

#[cfg(not(target_os = "android"))]
fn is_music_video(r: &Value) -> bool {
    fn scan(v: &Value, depth: i32) -> bool {
        if depth > 8 || v.is_null() { return false; }
        if let Some(m) = v.as_object() {
            if let Some(t) = m.get("musicVideoType").and_then(|x| x.as_str()) {
                if t == "MUSIC_VIDEO_TYPE_VIDEO" { return true; }
                if t == "MUSIC_VIDEO_TYPE_ATM" || t == "MUSIC_VIDEO_TYPE_USER_GENERATED_CONTENT" { return false; }
            }
            return m.values().any(|x| scan(x, depth + 1));
        }
        if let Some(a) = v.as_array() { return a.iter().any(|x| scan(x, depth + 1)); }
        false
    }
    scan(r, 0)
}

fn last_thumb(o: Option<&Value>) -> String {
    match o.and_then(first_thumbs) {
        Some(arr) => arr
            .last()
            .and_then(|t| t.get("url"))
            .and_then(|x| x.as_str())
            .map(upscale)
            .unwrap_or_default(),
        None => String::new(),
    }
}

fn parse_dur(s: &str) -> i64 {
    s.split(':')
        .filter_map(|p| p.trim().parse::<i64>().ok())
        .fold(0i64, |acc, n| acc * 60 + n)
}

fn flex_texts(r: &Value) -> Vec<String> {
    let cols = match r.get("flexColumns").and_then(|v| v.as_array()) {
        Some(c) => c,
        None => return Vec::new(),
    };
    cols.iter()
        .map(|c| {
            text(
                c.get("musicResponsiveListItemFlexColumnRenderer")
                    .and_then(|x| x.get("text")),
            )
        })
        .collect()
}

// ---- istekler ----

async fn fetch_page_config(app: &App, c: &str) -> PageConfig {
    let has_login = sapisid(c).is_some();
    let mut req = net::client()
        .get(format!("{ORIGIN}/"))
        .header("User-Agent", net::UA);
    if has_login {
        req = req.header("Cookie", c);
    }
    let html = match tokio::time::timeout(std::time::Duration::from_secs(15), req.send()).await {
        Ok(Ok(r)) => r.text().await.unwrap_or_default(),
        _ => return PageConfig::default(),
    };
    let grab = |key: &str| -> Option<String> {
        let pat = format!("\"{key}\"\\s*:\\s*\"([^\"]+)\"");
        regex_lite::Regex::new(&pat)
            .ok()
            .and_then(|re| re.captures(&html).map(|c| c[1].to_string()))
    };
    let version = grab("INNERTUBE_CLIENT_VERSION").unwrap_or_else(|| FALLBACK_VERSION.into());
    let auth_user = if has_login {
        grab("SESSION_INDEX")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "0".into())
    } else {
        "0".into()
    };
    let page_id = if has_login {
        grab("DELEGATED_SESSION_ID").filter(|s| !s.is_empty())
    } else {
        None
    };
    let _ = app;
    PageConfig {
        version,
        auth_user,
        page_id,
    }
}

async fn current_config(app: &App) -> PageConfig {
    let c = if app.account.logged_in() {
        app.account.cookie.lock().unwrap().clone()
    } else {
        String::new()
    };
    {
        let key = app.account.page_config_key.lock().unwrap().clone();
        if key == c {
            if let Some(cfg) = app.account.page_config.lock().unwrap().clone() {
                return cfg;
            }
        }
    }
    let cfg = fetch_page_config(app, &c).await;
    *app.account.page_config.lock().unwrap() = Some(cfg.clone());
    *app.account.page_config_key.lock().unwrap() = c;
    cfg
}

fn logged_out(r: &Value) -> bool {
    let arr = match r
        .get("responseContext")
        .and_then(|x| x.get("serviceTrackingParams"))
        .and_then(|x| x.as_array())
    {
        Some(a) => a,
        None => return false,
    };
    let mut yt_li_zero = false;
    for item in arr {
        let params = match item.get("params").and_then(|x| x.as_array()) {
            Some(p) => p,
            None => continue,
        };
        for p in params {
            let k = p.get("key").and_then(|x| x.as_str()).unwrap_or("");
            let v = p.get("value").and_then(|x| x.as_str()).unwrap_or("");
            if k == "logged_in" {
                return v == "0";
            }
            if k == "yt_li" && v == "0" {
                yt_li_zero = true;
            }
        }
    }
    yt_li_zero
}

fn logged_in_param(r: &Value) -> bool {
    let arr = match r
        .get("responseContext")
        .and_then(|x| x.get("serviceTrackingParams"))
        .and_then(|x| x.as_array())
    {
        Some(a) => a,
        None => return false,
    };
    for item in arr {
        let params = match item.get("params").and_then(|x| x.as_array()) {
            Some(p) => p,
            None => continue,
        };
        for p in params {
            let k = p.get("key").and_then(|x| x.as_str()).unwrap_or("");
            let v = p.get("value").and_then(|x| x.as_str()).unwrap_or("");
            if (k == "logged_in" || k == "yt_li") && v == "1" {
                return true;
            }
        }
    }
    false
}

fn is_authenticated_response(r: &Value) -> bool {
    !logged_out(r) && (first(r, "activeAccountHeaderRenderer").is_some() || logged_in_param(r))
}

async fn post_raw(
    app: &App,
    endpoint: &str,
    body: &Value,
    query: &str,
    cookie_str: &str,
    cfg: &PageConfig,
    send_auth: bool,
) -> Result<Value, String> {
    let mut payload = body.clone();
    if let Some(m) = payload.as_object_mut() {
        m.insert(
            "context".into(),
            json!({
                "client": {"clientName": "WEB_REMIX", "clientVersion": cfg.version, "hl": "tr", "gl": "TR"},
                "user": {}
            }),
        );
    }
    let has_login = send_auth && sapisid(cookie_str).is_some();
    let url = format!("{ORIGIN}/youtubei/v1/{endpoint}?prettyPrint=false{query}");
    let mut req = net::client()
        .post(&url)
        .header("User-Agent", net::UA)
        .header("Origin", ORIGIN)
        .header("X-Origin", ORIGIN)
        .header("Referer", format!("{ORIGIN}/"))
        .header("X-YouTube-Client-Name", "67")
        .header("X-YouTube-Client-Version", cfg.version.as_str())
        .json(&payload);
    if has_login {
        req = req.header("Cookie", cookie_str);
        if let Some(a) = auth_header(cookie_str) {
            req = req.header("Authorization", a);
        }
        req = req.header("X-Goog-AuthUser", cfg.auth_user.as_str());
        if let Some(pid) = &cfg.page_id {
            req = req.header("X-Goog-PageId", pid.as_str());
        }
    }
    let resp = tokio::time::timeout(std::time::Duration::from_secs(30), req.send())
        .await
        .map_err(|_| "YouTube zaman aşımı".to_string())?
        .map_err(|e| format!("YouTube istek hatası: {e}"))?;
    let code = resp.status().as_u16();
    if code == 401 || code == 403 {
        return Err(format!("oturum geçersiz (HTTP {code})"));
    }
    if !resp.status().is_success() {
        return Err(format!("YouTube HTTP {code}"));
    }
    let v: Value = resp.json().await.unwrap_or_else(|_| json!({}));
    let _ = app;
    Ok(v)
}

async fn post_once(app: &App, endpoint: &str, body: &Value, query: &str) -> Result<Value, String> {
    let logged = app.account.logged_in();
    let cookie = if logged {
        app.account.cookie.lock().unwrap().clone()
    } else {
        String::new()
    };
    let cfg = current_config(app).await;
    post_raw(app, endpoint, body, query, &cookie, &cfg, logged).await
}

/// Genel API çağrısı (Kotlin post).
pub async fn post(
    app: &App,
    endpoint: &str,
    body: Value,
    query: &str,
    require_auth: bool,
) -> Result<Value, String> {
    if require_auth && !app.account.logged_in() {
        return Err("önce giriş yap".into());
    }
    let r = post_once(app, endpoint, &body, query).await?;
    if require_auth && (!app.account.logged_in() || logged_out(&r)) {
        return Err("YouTube oturumu sona ermiş — yeniden giriş yap".into());
    }
    Ok(r)
}

// ---- hesap ----

#[cfg(not(target_os = "android"))]
pub async fn check_cookie(app: &App, candidate: &str) -> &'static str {
    if sapisid(candidate).is_none() {
        return "invalid";
    }
    let r = tokio::time::timeout(std::time::Duration::from_secs(20), async {
        let cfg = fetch_page_config(app, candidate).await;
        post_raw(
            app,
            "account/account_menu",
            &json!({}),
            "",
            candidate,
            &cfg,
            true,
        )
        .await
    })
    .await;
    match r {
        Ok(Ok(v)) => {
            if is_authenticated_response(&v) {
                "valid"
            } else {
                "invalid"
            }
        }
        _ => "error",
    }
}

pub async fn login(app: &App, cookie: &str) -> Result<(), String> {
    // Teşhis: yalnızca çerez adları yazılır, değerler yazılmaz.
    let names: Vec<String> = cookie_parts(cookie)
        .iter()
        .map(|p| p.split('=').next().unwrap_or("").to_string())
        .collect();
    app.log.add(
        "DBG",
        &format!(
            "giriş çerezi: {} adet [{}], SAPISID={}",
            names.len(),
            names.join(","),
            if sapisid(cookie).is_some() { "var" } else { "yok" }
        ),
    );
    if sapisid(cookie).is_none() {
        return Err("Çerezde SAPISID yok — YouTube alanına giriş yapıldığından emin ol".into());
    }
    let cfg = fetch_page_config(app, cookie).await;
    app.log.add("DBG", &format!("sayfa sürümü: {}", cfg.version));
    let r = match post_raw(
        app,
        "account/account_menu",
        &json!({}),
        "",
        cookie,
        &cfg,
        true,
    )
    .await
    {
        Ok(v) => v,
        Err(e) => return Err(format!("hesap menüsü: {e}")),
    };
    if !is_authenticated_response(&r) {
        app.log.add(
            "DBG",
            &format!(
                "hesap menüsü oturumsuz (loggedOut={}, header={})",
                logged_out(&r),
                first(&r, "activeAccountHeaderRenderer").is_some()
            ),
        );
        return Err("YouTube oturumu doğrulanamadı".into());
    }
    if let Some(h) = first(&r, "activeAccountHeaderRenderer") {
        app.account_store
            .put("name", Some(&text(h.get("accountName"))));
        app.account_store
            .put("handle", Some(&text(h.get("channelHandle"))));
        app.account_store
            .put("photo", Some(&last_thumb(h.get("accountPhoto"))));
    }
    *app.account.cookie.lock().unwrap() = cookie.to_string();
    *app.account.verified.lock().unwrap() = Some(cookie.to_string());
    *app.account.page_config.lock().unwrap() = Some(cfg.clone());
    *app.account.page_config_key.lock().unwrap() = cookie.to_string();
    // Varsayılan: gerçek giriş. restore() önyükleme geri yüklemesini true yapar.
    *app.account.auto.lock().unwrap() = false;
    app.account_store.put("restoreDisabled", None);
    if let Some(s) = &app.yt_secure {
        // Çerez değişmediyse yeniden şifreleme (PowerShell/DPAPI) yapma — açılışta gereksiz maliyet.
        if s.get("cookie").as_deref() != Some(cookie) {
            s.put("cookie", Some(cookie));
        }
    } else if app.yt_cookie_store.get("cookie").as_deref() != Some(cookie) {
        // Android/Linux: uygulamanın özel klasöründe saklanır.
        app.yt_cookie_store.put("cookie", Some(cookie));
    }
    app.account_store.put("expired", None);
    app.account
        .rev
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    app.log.add("SYS", "YouTube hesabına giriş yapıldı");
    Ok(())
}

pub fn logout(app: &App) {
    *app.account.cookie.lock().unwrap() = String::new();
    *app.account.verified.lock().unwrap() = None;
    *app.account.auto.lock().unwrap() = false;
    *app.account.page_config.lock().unwrap() = None;
    *app.account.page_config_key.lock().unwrap() = String::new();
    if let Some(s) = &app.yt_secure {
        s.put("cookie", None);
    }
    app.yt_cookie_store.clear();
    app.account_store.clear();
    app.account_store.put("restoreDisabled", Some("true"));
    app.account
        .rev
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    app.library.bump();
    app.log.add("SYS", "YouTube hesabından çıkış yapıldı");
}

pub fn account_json(app: &App) -> Value {
    json!({
        "loggedIn": app.account.logged_in(),
        "auto": *app.account.auto.lock().unwrap(),
        "name": app.account_store.get("name").unwrap_or_default(),
        "handle": app.account_store.get("handle").unwrap_or_default(),
        "photo": app.account_store.get("photo").unwrap_or_default(),
        "syncedAt": app.account_store.get("syncedAt").and_then(|s| s.parse::<i64>().ok()).unwrap_or(0),
        "expired": app.account_store.get("expired").as_deref() == Some("true"),
    })
}

/// Kayıtlı çerezi yükle; yoksa tarayıcı profilini dene.
pub async fn restore(app: &App) {
    use std::sync::atomic::Ordering;
    let finish = |app: &App| app.account.ready.store(true, Ordering::SeqCst);
    {
        let mut r = app.account.restored.lock().unwrap();
        if *r {
            return;
        }
        *r = true;
    }
    if app.account.logged_in()
        || app.account_store.get("restoreDisabled").as_deref() == Some("true")
    {
        finish(app);
        return;
    }
    let saved = match &app.yt_secure {
        Some(s) => s.get("cookie").unwrap_or_default(),
        None => app.yt_cookie_store.get("cookie").unwrap_or_default(),
    };
    if sapisid(&saved).is_some() {
        if login(app, &saved).await.is_ok() {
            *app.account.auto.lock().unwrap() = true;
            finish(app);
            return;
        }
        // Oturum süresi dolmuş: arayüz "tekrar giriş yap" der.
        app.account_store.put("expired", Some("true"));
        app.log.add("DBG", "kayıtlı YouTube oturumu reddedildi");
    }
    #[cfg(not(target_os = "android"))]
    if let Some(cand) = crate::browserlogin::fresh_yt_cookie(app).await {
        if login(app, &cand).await.is_ok() {
            *app.account.auto.lock().unwrap() = true;
        }
    }
    finish(app);
}

/// Oynatma başlangıcını YT Music geçmişine bildir.
pub async fn report_playback(app: &App, video_id: &str) -> bool {
    if !app.account.logged_in() || video_id.len() != 11 {
        return false;
    }
    let day = (now_ms() / 86_400_000) as i64 - 1;
    let body = json!({
        "video_id": video_id,
        "playbackContext": {"contentPlaybackContext": {"signatureTimestamp": day}}
    });
    match post(app, "player", body, "", true).await {
        Ok(_) => true,
        Err(e) => {
            app.log
                .add("DBG", &format!("YT geçmiş bildirimi başarısız: {e}"));
            false
        }
    }
}

// ---- şarkı/kart ayrıştırma ----

fn song_of(r: &Value) -> Option<Song> {
    if r.get("musicItemRendererDisplayPolicy")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .contains("GREY_OUT")
    {
        return None;
    }
    let vid = r
        .get("playlistItemData")
        .and_then(|x| x.get("videoId"))
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .or_else(|| {
            first(r, "watchEndpoint")
                .and_then(|w| {
                    w.get("videoId")
                        .and_then(|x| x.as_str())
                        .map(|s| s.to_string())
                })
                .filter(|s| !s.is_empty())
        })?;
    let cols = r.get("flexColumns").and_then(|x| x.as_array());
    let col = |i: usize| -> Option<Value> {
        cols.and_then(|c| c.get(i))
            .and_then(|x| x.get("musicResponsiveListItemFlexColumnRenderer"))
            .and_then(|x| x.get("text"))
            .cloned()
    };
    let mut dur = text(
        r.get("fixedColumns")
            .and_then(|x| x.as_array())
            .and_then(|a| a.first())
            .and_then(|x| x.get("musicResponsiveListItemFixedColumnRenderer"))
            .and_then(|x| x.get("text")),
    );
    if parse_dur(&dur) == 0 {
        let t2 = text(col(1).as_ref());
        for part in t2.split(" • ") {
            let p = part.trim();
            if p.contains(':') && p.split(':').all(|x| x.trim().parse::<i64>().is_ok()) {
                dur = p.to_string();
                break;
            }
        }
    }
    // Alt satır "Sanatçı • Albüm" ya da video satırında "1,4 Mn görüntüleme"
    // olabilir; izlenme/dinlenme sayısı sanatçı sanılmasın.
    let mut artist = String::new();
    let mut views = String::new();
    for t in flex_texts(r).into_iter().skip(1) {
        for part in t.split(|ch| ch == '•' || ch == '·').map(|x| x.trim().to_string()) {
            if part.is_empty() {
                continue;
            }
            if is_views_token(&part) {
                if views.is_empty() { views = part; }
                continue;
            }
            if artist.is_empty() && !is_kind_token(&part) && !is_dur_token(&part) {
                artist = part
                    .trim_matches(|ch: char| ch == '·' || ch == '•' || ch.is_whitespace())
                    .trim_end_matches(" - Topic")
                    .trim()
                    .to_string();
            }
        }
    }
    Some(Song {
        id: format!("yt:{vid}"),
        title: {
            let t = text(col(0).as_ref());
            if t.is_empty() {
                "?".into()
            } else {
                t
            }
        },
        artist,
        album: String::new(),
        duration_sec: parse_dur(&dur),
        thumb: {
            let t = last_thumb(r.get("thumbnail"));
            if t.is_empty() {
                video_thumb(&vid)
            } else {
                t
            }
        },
        file: None,
        added_at: now_ms(),
        liked: false,
        played_at: 0,
        plays: 0,
        video: is_music_video(r),
    })
}

pub fn is_views_token(s: &str) -> bool {
    let l = s.to_lowercase();
    l.contains("görüntüleme") || l.contains("izlenme") || l.contains("dinlenme")
        || l.contains("oynatma") || l.contains("view") || l.contains("play") || l.contains("watch")
}

fn is_dur_token(s: &str) -> bool {
    let t = s.trim();
    t.contains(':')
        && t.split(':')
            .all(|p| !p.is_empty() && p.trim().chars().all(|c| c.is_ascii_digit()))
}

fn is_kind_token(s: &str) -> bool {
    let l = s.to_lowercase();
    l == "albüm" || l == "album" || l == "single" || l == "ep" || l == "şarkı" || l == "song"
        || l == "video" || l == "liste" || l == "playlist" || l.starts_with("oynatma listesi")
}

fn card(it: &Value, artists: bool) -> Option<Value> {
    let title = text(it.get("title"));
    if title.is_empty() {
        return None;
    }
    let sub = text(it.get("subtitle"));
    let thumb = last_thumb(it.get("thumbnailRenderer"));
    let nav = it.get("navigationEndpoint");
    if artists {
        if let Some(uc) = nav
            .and_then(|n| n.get("browseEndpoint"))
            .and_then(|b| b.get("browseId"))
            .and_then(|x| x.as_str())
            .filter(|b| b.starts_with("UC"))
        {
            return Some(
                json!({"kind":"artist","id":uc,"artist":uc,"title":title,"sub":sub,"thumb":thumb}),
            );
        }
    }
    let parts: Vec<String> = sub
        .split(" • ")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if let Some(vid) = nav
        .and_then(|n| n.get("watchEndpoint"))
        .and_then(|w| w.get("videoId"))
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
    {
        // Alt satır kalıpları: "Sanatçı • 1,4 Mn görüntüleme", "Albüm • Sanatçı",
        // "Single • Sanatçı", "Şarkı • Sanatçı". Sanatçıyı ve izlenmeyi ayır.
        let views = parts.iter().find(|p| is_views_token(p)).cloned().unwrap_or_default();
        let artist = parts
            .iter()
            .find(|p| !is_kind_token(p) && !is_views_token(p) && !is_dur_token(p))
            .cloned()
            .unwrap_or_default()
            .trim_end_matches(" - Topic")
            .trim()
            .to_string();
        let dur_card = parts.iter().find(|x| x.contains(':') && x.split(':').all(|p| p.trim().parse::<i64>().is_ok())).map(|x| parse_dur(x)).unwrap_or(0);
        let mut s = Song {
            id: format!("yt:{vid}"),
            title,
            artist,
            album: String::new(),
            duration_sec: dur_card,
            thumb: if thumb.is_empty() {
                video_thumb(vid)
            } else {
                thumb
            },
            file: None,
            added_at: now_ms(),
            liked: false,
            played_at: 0,
            plays: 0,
            video: is_music_video(it),
        };
        s.thumb = fix_thumb(&s.thumb);
        let mut o = s.ui_json();
        if let Some(m) = o.as_object_mut() {
            m.insert("kind".into(), json!("song"));
            m.insert("sub".into(), json!(sub));
            if !views.is_empty() {
                m.insert("views".into(), json!(views));
            }
        }
        return Some(o);
    }
    let bid = nav
        .and_then(|n| n.get("browseEndpoint"))
        .and_then(|b| b.get("browseId"))
        .and_then(|x| x.as_str())
        .unwrap_or("");
    if bid.starts_with("MPRE") {
        // Albüm / single: bridge MPRE kimliğini albüm sayfası olarak açar.
        return Some(json!({"kind":"album","list":bid,"title":title,"artist":sub,"thumb":thumb}));
    }
    let list = if bid.starts_with("VL") {
        Some(bid.trim_start_matches("VL").to_string())
    } else {
        nav.and_then(|n| n.get("watchPlaylistEndpoint"))
            .and_then(|w| w.get("playlistId"))
            .and_then(|x| x.as_str())
            .map(|s| s.to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                first(it, "watchPlaylistEndpoint")
                    .and_then(|w| {
                        w.get("playlistId")
                            .and_then(|x| x.as_str())
                            .map(|s| s.to_string())
                    })
                    .filter(|s| !s.is_empty())
            })
    }?;
    Some(json!({"kind":"list","list":list,"title":title,"artist":sub,"thumb":thumb}))
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let h = std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(h, 16) { out.push(v); i += 3; continue; }
        }
        out.push(b[i]); i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
/// Raf öğelerindeki liste kimliklerini virgüllü tek metinde toplar.
fn shelf_list_ids(items: &[Value]) -> String {
    let mut out: Vec<String> = Vec::new();
    for it in items {
        if it.get("kind").and_then(|x| x.as_str()) == Some("list") {
            if let Some(lst) = it.get("list").and_then(|x| x.as_str()) {
                if !lst.is_empty() && !out.iter().any(|x| x == lst) {
                    out.push(lst.to_string());
                }
            }
        }
    }
    out.join(",")
}


fn header_all(head_node: Option<&Value>) -> Option<(String, String)> {
    // musicCarouselShelfBasicHeaderRenderer.moreContentButton.browseEndpoint:
    // browseId (VL…/MPAD…/U …) ya da watchEndpoint.watchPlaylistEndpoint.playlistId (RD…)
    // UC kanallarında browseId + params birlikte hedef sekmeye gider
    let btn = first(head_node?, "moreContentButton")?;
    let be = first(&btn, "browseEndpoint");
    if let Some(b) = &be {
        if let Some(pid) = b.get("browseId").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
            // Sadece gerçek liste/sayfa kimlikleri: VL/MPLA/MPRE/RD ya da UC sanatçı.
            // FEmusic_* bölümleri liste sayfası değildir (gövde koleksiyonu yok).
            let ok = pid.starts_with("VL") || pid.starts_with("MPRE") || pid.starts_with("RD") || pid.starts_with("UC") || (pid.starts_with("MP") && pid.len() > 4);
            let params = pct_decode(b.get("params").and_then(|x| x.as_str()).unwrap_or(""));
            if ok { return Some((pid.to_string(), params)); }
            return None;
        }
    }
    let we = first(&btn, "watchEndpoint");
    if let Some(w) = &we {
        if let Some(pid) = w.get("playlistId").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
            return Some((pid.to_string(), String::new()));
        }
    }
    None
}

// ---- içerik uç noktaları ----

pub async fn playlist_page(
    app: &App,
    id: &str,
    limit: usize,
    require_auth: bool,
) -> Result<(Option<String>, Vec<Song>), String> {
    let (name, rows) = playlist_rows(app, id, limit, require_auth, false).await?;
    Ok((name, rows.into_iter().map(|(song, _)| song).collect()))
}

fn playlist_set_id(item: &Value, song: &Song) -> Option<String> {
    for path in ["/playlistItemData/playlistSetVideoId", "/playlistItemData/setVideoId"] {
        if let Some(id) = item.pointer(path).and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
            return Some(id.to_owned());
        }
    }
    // Some responses only include the row identifier in the remove menu.
    let video = song.video_id();
    for endpoint in all(item.get("menu")?, "playlistEditEndpoint") {
        for action in endpoint["actions"].as_array().into_iter().flatten() {
            if action["action"] == "REMOVE_VIDEO" && action["removedVideoId"] == video {
                if let Some(id) = action["setVideoId"].as_str().filter(|s| !s.trim().is_empty()) {
                    return Some(id.to_owned());
                }
            }
        }
    }
    None
}

fn playlist_row(
    item: &Value,
    seen: &mut HashSet<String>,
    likes: bool,
) -> Option<(Song, Option<String>)> {
    let song = song_of(item)?;
    let set_id = if likes { None } else { playlist_set_id(item, &song) };
    let key = match &set_id {
        Some(id) => format!("set:{id}"),
        None if likes => song.id.clone(),
        // Keep unkeyed copies visible so a video-only edit cannot silently target both.
        None => return Some((song, None)),
    };
    seen.insert(key).then_some((song, set_id))
}

async fn playlist_rows(
    app: &App,
    id: &str,
    limit: usize,
    require_auth: bool,
    syncing: bool,
) -> Result<(Option<String>, Vec<(Song, Option<String>)>), String> {
    let clean = id.trim_start_matches("VL");
    let r0 = post(
        app,
        "browse",
        json!({"browseId": format!("VL{clean}")}),
        "",
        require_auth,
    )
    .await?;
    let head = first(&r0, "musicResponsiveHeaderRenderer")
        .or_else(|| first(&r0, "musicDetailHeaderRenderer"))
        .or_else(|| first(&r0, "musicEditablePlaylistDetailHeaderRenderer"));
    let name = {
        let n = text(head.as_ref().and_then(|h| h.get("title")));
        if !n.is_empty() {
            Some(n)
        } else {
            let n2 = text(first(head.as_ref().unwrap_or(&Value::Null), "title").as_ref());
            if n2.is_empty() {
                None
            } else {
                Some(n2)
            }
        }
    };
    let shelf =
        first(&r0, "musicPlaylistShelfRenderer").or_else(|| first(&r0, "musicShelfRenderer"));
    let mut out: Vec<(Song, Option<String>)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    #[cfg(target_os = "android")]
    let album_info = clean.starts_with("OLAK5uy").then(|| (
        album_artist(head.as_ref()), last_thumb(head.as_ref().and_then(|h| h.get("thumbnail")))
    ));
    let mut cur = shelf.unwrap_or_else(|| r0.clone());
    let mut pages = 0;
    loop {
        for it in all(&cur, "musicResponsiveListItemRenderer") {
            if let Some((s, set_id)) = playlist_row(&it, &mut seen, clean == "LM") {
                if !syncing && set_id.is_none() && clean != "LM" && !seen.insert(s.id.clone()) {
                    continue;
                }
                #[cfg(target_os = "android")]
                let s = match &album_info {
                    Some((artist, cover)) => album_track(s, artist, cover),
                    None => s,
                };
                out.push((s, set_id));
            }
        }
        if out.len() >= limit {
            break;
        }
        let token = first(&cur, "continuationCommand")
            .and_then(|c| {
                c.get("token")
                    .and_then(|x| x.as_str())
                    .map(|s| s.to_string())
            })
            .filter(|s| !s.is_empty())
            .or_else(|| {
                first(&cur, "nextContinuationData")
                    .and_then(|c| {
                        c.get("continuation")
                            .and_then(|x| x.as_str())
                            .map(|s| s.to_string())
                    })
                    .filter(|s| !s.is_empty())
            });
        match token {
            Some(t) if pages < 100 => {
                pages += 1;
                cur = post(
                    app,
                    "browse",
                    json!({"continuation": t}),
                    &format!("&ctoken={t}&continuation={t}&type=next"),
                    require_auth,
                )
                .await?;
            }
            _ => break,
        }
    }
    out.truncate(limit);
    Ok((name, out))
}

fn panel_songs(r: &Value) -> Vec<Song> {
    let mut out: Vec<Song> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for v in all(r, "playlistPanelVideoRenderer") {
        let vid = match v
            .get("videoId")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
        {
            Some(s) => s.to_string(),
            None => continue,
        };
        let by = {
            let a = text(v.get("shortBylineText"));
            if a.is_empty() {
                text(v.get("longBylineText"))
            } else {
                a
            }
        };
        let id = format!("yt:{vid}");
        if !seen.insert(id.clone()) {
            continue;
        }
        out.push(Song {
            id,
            title: {
                let t = text(v.get("title"));
                if t.is_empty() {
                    "?".into()
                } else {
                    t
                }
            },
            artist: by.split(" • ").next().unwrap_or("").trim().to_string(),
            album: String::new(),
            duration_sec: parse_dur(&text(v.get("lengthText"))),
            thumb: {
                let t = last_thumb(v.get("thumbnail"));
                if t.is_empty() {
                    video_thumb(&vid)
                } else {
                    t
                }
            },
            file: None,
            added_at: now_ms(),
            liked: false,
            played_at: 0,
            plays: 0,
            video: cfg!(target_os = "android") && is_music_video(&v),
        });
    }
    out
}

async fn radio(app: &App, id: &str) -> Result<(Option<String>, Vec<Song>), String> {
    let r = post(
        app,
        "next",
        json!({"playlistId": id, "isAudioOnly": true, "enablePersistentPlaylistPanel": true}),
        "",
        false,
    )
    .await?;
    let panel = first(&r, "playlistPanelRenderer");
    let name = text(panel.as_ref().and_then(|p| p.get("title")));
    Ok((
        if name.is_empty() { None } else { Some(name) },
        panel_songs(&r),
    ))
}

/// Liste aç: {name, songs}. (Kotlin openList)
pub async fn open_list(app: &App, id: &str) -> Result<Value, String> {
    let (name, songs) = if id.starts_with("RD") {
        radio(app, id).await?
    } else {
        playlist_page(app, id, 5000, false).await?
    };
    if songs.is_empty() {
        return Err("liste boş ya da açılamadı".into());
    }
    let arr: Vec<Value> = songs.iter().map(|s| s.ui_json()).collect();
    Ok(json!({"name": name.unwrap_or_else(|| "liste".into()), "songs": arr}))
}

/// Radyo/karışık paneli + çipler. (Kotlin radioPanel)
pub async fn radio_panel(app: &App, video_id: &str, chip: Option<&Value>) -> Result<Value, String> {
    let mut body = Map::new();
    body.insert("isAudioOnly".into(), json!(true));
    body.insert("enablePersistentPlaylistPanel".into(), json!(true));
    match chip {
        Some(c) => {
            let vid = c
                .get("vid")
                .and_then(|x| x.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(video_id);
            let pl = c
                .get("pl")
                .and_then(|x| x.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("RDAMVM{video_id}"));
            body.insert("videoId".into(), json!(vid));
            body.insert("playlistId".into(), json!(pl));
            if let Some(p) = c
                .get("params")
                .and_then(|x| x.as_str())
                .filter(|s| !s.is_empty())
            {
                body.insert("params".into(), json!(p));
            }
        }
        None => {
            body.insert("videoId".into(), json!(video_id));
            body.insert("playlistId".into(), json!(format!("RDAMVM{video_id}")));
        }
    }
    let r = post(app, "next", Value::Object(body), "", false).await?;
    let mut chips = Vec::new();
    for c in all(&r, "chipCloudChipRenderer") {
        let title = text(c.get("text"));
        if title.is_empty() {
            continue;
        }
        let we = match first(
            c.get("navigationEndpoint").unwrap_or(&Value::Null),
            "watchEndpoint",
        ) {
            Some(w) => w,
            None => continue,
        };
        chips.push(json!({
            "title": title,
            "pl": we.get("playlistId").and_then(|x| x.as_str()).unwrap_or(""),
            "params": we.get("params").and_then(|x| x.as_str()).unwrap_or(""),
            "vid": we.get("videoId").and_then(|x| x.as_str()).unwrap_or(""),
            "sel": c.get("isSelected").and_then(|x| x.as_bool()).unwrap_or(false),
        }));
    }
    let songs: Vec<Value> = panel_songs(&r).iter().map(|s| s.ui_json()).collect();
    Ok(json!({"songs": songs, "chips": chips}))
}

pub async fn similar(app: &App, video_id: &str) -> Result<Value, String> {
    open_list(app, &format!("RDAMVM{video_id}")).await
}

/// Ana sayfa rafından "Diğer": gerçek hedefi aç (UC → sanatçı, diğerleri → browse sayfası).
pub async fn open_section(app: &App, id: &str, params: &str, extra_ids: &str, title: &str) -> Result<Value, String> {
    // RD özet listesi: önce radyo paneli, boşsa VL ile browse.
    if id.starts_with("RD") {
        let mut songs: Vec<Song> = Vec::new();
        if let Ok(v) = radio(app, id).await {
            if !v.1.is_empty() {
                let arr: Vec<Value> = v.1.iter().map(|sg| sg.ui_json()).collect();
                return Ok(json!({"name": v.0.unwrap_or_else(|| id.to_string()), "songs": arr}));
            }
        }
        let mut page_name = id.to_string();
        if let Ok((nm, ls)) = playlist_page(app, id, 500, false).await {
            if let Some(n) = nm { if !n.is_empty() { page_name = n; } }
            songs.extend(ls);
        }
        if !songs.is_empty() {
            let arr: Vec<Value> = songs.iter().map(|sg| sg.ui_json()).collect();
            return Ok(json!({"name": page_name, "songs": arr}));
        }
        return Err("YouTube HTTP 400".into());
    }
    // Rafın kendi liste kartları (örn. "Özetler": LR…/RD… özet listeleri) verildiğinde
    // sayfayı onların şarkılarıyla doldur. UC+params browse'u varsayılan sekmeyi veriyor.
    if id.starts_with("UC") && !extra_ids.is_empty() {
        let mut songs: Vec<Song> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for raw in extra_ids.split(',') {
            let lid = raw.trim();
            if lid.is_empty() {
                continue;
            }
            let opened = if lid.starts_with("RD") {
                match radio(app, lid).await {
                    Ok(v) if !v.1.is_empty() => Ok(v),
                    _ => playlist_page(app, lid, 500, false).await,
                }
            } else {
                playlist_page(app, lid, 500, false).await
            };
            if let Ok((_, ls)) = opened {
                for sg in ls {
                    if seen.insert(sg.id.clone()) {
                        songs.push(sg);
                    }
                }
            }
            if songs.len() >= 500 {
                break;
            }
        }
        if !songs.is_empty() {
            let arr: Vec<Value> = songs.iter().map(|sg| sg.ui_json()).collect();
            let page_name = if !title.is_empty() { title.to_string() } else { id.to_string() };
            return Ok(json!({"name": page_name, "songs": arr}));
        }
    }
    if id.starts_with("UC") && !id.starts_with("UC.") && params.is_empty() {
        let a = artist(app, id).await?;
        let name = a.get("name").cloned().unwrap_or(Value::String("sanatçı".into()));
        let mut songs: Vec<Value> = a.get("songs").cloned().and_then(|v| v.as_array().cloned()).unwrap_or_default();
        // "Özetler" rafının UC kimliği bir kanal sayfasıdır; şarkı rafı yok,
        // içinde özet oynatma listeleri var. Şarkı listesi boşsa listelerin
        // (ve raflardaki liste kartlarının) içindeki gerçek şarkıları topla.
        if songs.is_empty() {
            let mut seen: HashSet<String> = HashSet::new();
            let mut list_ids: Vec<String> = Vec::new();
            let mut push_id = |v: &Value| {
                if let Some(lst) = v.get("list").and_then(|x| x.as_str()) {
                    let k = if lst.starts_with("RD") { lst.to_string() } else if lst.starts_with("VL") { lst.to_string() } else { format!("VL{lst}") };
                    if list_ids.len() < 6 && !list_ids.contains(&k) { list_ids.push(k); }
                }
            };
            for v in a.get("lists").and_then(|x| x.as_array()).cloned().unwrap_or_default().iter() { push_id(v); }
            for sh in a.get("shelves").and_then(|x| x.as_array()).cloned().unwrap_or_default().iter() {
                for v in sh.get("items").and_then(|x| x.as_array()).cloned().unwrap_or_default().iter() {
                    if v.get("kind").and_then(|x| x.as_str()) == Some("list") { push_id(v); }
                }
            }
            for lid in list_ids {
                let opened = if lid.starts_with("RD") { radio(app, &lid).await } else { playlist_page(app, &lid, 500, false).await };
                if let Ok((_, ls)) = opened {
                    for s in ls {
                        if seen.insert(s.id.clone()) { songs.push(s.ui_json()); }
                    }
                }
                if songs.len() >= 500 { break; }
            }
        }
        let mut out = Map::new();
        out.insert("name".into(), name);
        out.insert("songs".into(), Value::Array(songs));
        return Ok(Value::Object(out));
    }
    // browse sayfası: musicShelfRenderer / musicCarouselShelfRenderer içindeki tüm şarkı+kartlar
    let mut body0 = json!({"browseId": id});
    if !params.is_empty() { body0["params"] = json!(params); }
    let mut r = post(app, "browse", body0, "", app.account.logged_in()).await?;
    let mut songs: Vec<Song> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut card_lists: Vec<String> = Vec::new();
    let mut pages = 0;
    loop {
        for sh in all(&r, "musicShelfRenderer") {
            for c in sh.get("contents").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
                if let Some(li) = c.get("musicResponsiveListItemRenderer") {
                    if let Some(s) = song_of(li) {
                        if seen.insert(s.id.clone()) { songs.push(s); }
                    }
                }
            }
        }
        for sh in all(&r, "musicCarouselShelfRenderer") {
            for c in sh.get("contents").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
                if let Some(li) = c.get("musicResponsiveListItemRenderer") {
                    if let Some(s) = song_of(li) {
                        if seen.insert(s.id.clone()) { songs.push(s); }
                    }
                }
                if let Some(tw) = c.get("musicTwoRowItemRenderer") {
                    if let Some(cardv) = card(tw, true) {
                        if cardv.get("kind").and_then(|x| x.as_str()) == Some("list") {
                            if let Some(lst) = cardv.get("list").and_then(|x| x.as_str()) {
                                let k = lst.to_string();
                                if !card_lists.contains(&k) { card_lists.push(k); }
                            }
                        }
                        if cardv.get("kind").and_then(|x| x.as_str()) == Some("song") {
                            let sid = cardv.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string();
                            if !sid.is_empty() && seen.insert(sid.clone()) {
                                let s = Song::new(sid, cardv.get("title").and_then(|x| x.as_str()).unwrap_or("?").to_string(), cardv.get("artist").and_then(|x| x.as_str()).unwrap_or("").to_string(), cardv.get("dur").and_then(|x| x.as_i64()).unwrap_or(0), cardv.get("thumb").and_then(|x| x.as_str()).unwrap_or("").to_string());
                                songs.push(s);
                            }
                        }
                    }
                }
            }
        }
        if songs.len() >= 500 { break; }
        let token = first(&r, "nextContinuationData")
            .and_then(|c| c.get("continuation").and_then(|x| x.as_str()).map(|s| s.to_string()))
            .filter(|s| !s.is_empty())
            .or_else(|| first(&r, "continuationCommand").and_then(|c| c.get("token").and_then(|x| x.as_str()).map(|s| s.to_string())))
            .filter(|s| !s.is_empty());
        match token {
            Some(t) if pages < 10 => {
                pages += 1;
                r = post(app, "browse", json!({"continuation": t}), &format!("&ctoken={t}&continuation={t}&type=next"), app.account.logged_in()).await?;
            }
            _ => break,
        }
    }
    {
        // Sayfada liste kartları varsa (Özet listeleri gibi) içlerini de aç:
        // UC+params sayfası yalnız bu kartları verir, şarkı listesi boş kalır.
        let mut seen2: HashSet<String> = songs.iter().map(|s| s.id.clone()).collect();
        for lst in &card_lists {
            if songs.len() >= 500 { break; }
            let opened = if lst.starts_with("RD") { radio(app, lst).await } else { playlist_page(app, lst, 500, false).await };
            if let Ok((_, ls)) = opened {
                for s in ls { if seen2.insert(s.id.clone()) { songs.push(s); } }
            }
        }
    }
    if songs.is_empty() {
        return Err("bölüm açılamadı ya da boş".into());
    }
    let arr: Vec<Value> = songs.iter().map(|s| s.ui_json()).collect();
    let pname = {
        let n = text(first(&r, "musicResponsiveHeaderRenderer").or_else(|| first(&r, "musicDetailHeaderRenderer")).or_else(|| first(&r, "musicEditablePlaylistDetailHeaderRenderer")).as_ref().and_then(|h| h.get("title")));
        if n.is_empty() { id.to_string() } else { n }
    };
    Ok(json!({"name": pname, "songs": arr}))
}

/// Ana sayfa. (Kotlin home)
fn home_shelf(
    title: String,
    strap: String,
    avatar: String,
    items: Vec<Value>,
    rows: usize,
    allp: Option<(String, String)>,
) -> Value {
    let all = allp.as_ref().map(|x| x.0.clone());
    let all_lists = shelf_list_ids(&items);
    let mut obj = json!({
        "title": title,
        "strap": strap,
        "avatar": avatar,
        "rows": rows * 2 > items.len(),
        "items": items,
    });
    if !all_lists.is_empty() {
        obj["allLists"] = json!(all_lists);
    }
    if let Some(a) = all {
        obj["all"] = json!(a);
        if let Some((_, prm)) = &allp {
            if !prm.is_empty() {
                obj["allParams"] = json!(prm);
            }
        }
    }
    obj
}

fn home_collect(r: &Value, out: &mut Vec<Value>, titles: &mut HashSet<String>) {
    let mut push = |sh: &Value, head_opt: Option<&Value>, title: String, out: &mut Vec<Value>| {
        if title.is_empty() || titles.contains(&title) {
            return;
        }
        let contents = match sh.get("contents").and_then(|x| x.as_array()) {
            Some(c) => c.clone(),
            None => return,
        };
        let mut items = Vec::new();
        let mut rows = 0;
        for c in &contents {
            if let Some(li) = c.get("musicResponsiveListItemRenderer") {
                if let Some(s) = song_of(li) {
                    let mut o = s.ui_json();
                    if let Some(m) = o.as_object_mut() {
                        m.insert("kind".into(), json!("song"));
                    }
                    items.push(o);
                    rows += 1;
                }
            }
            if let Some(tw) = c.get("musicTwoRowItemRenderer") {
                if let Some(mut cardv) = card(tw, true) {
                    if tw
                        .get("aspectRatio")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .contains("16_9")
                    {
                        if let Some(m) = cardv.as_object_mut() {
                            m.insert("wide".into(), json!(true));
                        }
                    }
                    items.push(cardv);
                }
            }
        }
        if items.is_empty() {
            return;
        }
        let allp = header_all(head_opt);
        let strap = text(
            head_opt
                .and_then(|h| h.get("subtitle"))
                .or_else(|| head_opt.and_then(|h| h.get("strapline"))),
        );
        let avatar = last_thumb(head_opt.and_then(|h| h.get("thumbnail")));
        titles.insert(title.clone());
        out.push(home_shelf(title, strap, avatar, items, rows, allp));
    };
    for sh in all(r, "musicCarouselShelfRenderer") {
        let head = first(&sh, "musicCarouselShelfBasicHeaderRenderer");
        let title = text(head.as_ref().and_then(|h| h.get("title")));
        push(&sh, head.as_ref(), title, out);
    }
    // Ana sayfada bazı bölümler karusel değil, tek sütun liste olarak gelir.
    for sh in all(r, "musicShelfRenderer") {
        let title = text(sh.get("title"));
        push(&sh, Some(&sh), title, out);
    }
}

pub async fn home(app: &App, params: Option<&str>) -> Result<Value, String> {
    let mut out = Vec::new();
    let mut titles: HashSet<String> = HashSet::new();
    let require_auth = app.account.logged_in();
    let mut body = Map::new();
    body.insert("browseId".into(), json!("FEmusic_home"));
    if let Some(p) = params.filter(|p| !p.is_empty()) {
        body.insert("params".into(), json!(p));
    }
    let mut r = post(app, "browse", Value::Object(body), "", require_auth).await?;
    let mut chips = Vec::new();
    for c in all(&r, "chipCloudChipRenderer") {
        let t = text(c.get("text"));
        if t.is_empty() {
            continue;
        }
        let p = c
            .get("navigationEndpoint")
            .and_then(|n| n.get("browseEndpoint"))
            .and_then(|b| b.get("params"))
            .and_then(|x| x.as_str())
            .unwrap_or("");
        chips.push(json!({"title": t, "params": p, "on": c.get("isSelected").and_then(|x| x.as_bool()).unwrap_or(false)}));
    }
    if !chips.is_empty() {
        out.push(json!({"chips": chips}));
    }
    let mut pages = 0;
    loop {
        home_collect(&r, &mut out, &mut titles);
        let token = first(&r, "nextContinuationData")
            .and_then(|c| {
                c.get("continuation")
                    .and_then(|x| x.as_str())
                    .map(|s| s.to_string())
            })
            .filter(|s| !s.is_empty())
            .or_else(|| {
                first(&r, "continuationCommand")
                    .and_then(|c| {
                        c.get("token")
                            .and_then(|x| x.as_str())
                            .map(|s| s.to_string())
                    })
                    .filter(|s| !s.is_empty())
            });
        match token {
            Some(t) if pages < 6 => {
                pages += 1;
                r = post(
                    app,
                    "browse",
                    json!({"continuation": t}),
                    &format!("&ctoken={t}&continuation={t}&type=next"),
                    require_auth,
                )
                .await?;
            }
            _ => break,
        }
    }
    // Ana sayfa bazen az bölüm döner; Keşfet'ten gerçek YTM rafları eklenir
    // (yeni albümler/single'lar, Trend, yeni müzik videoları). Başlık tekrarı yok.
    if out.len() < 16 && params.map(|p| p.is_empty()).unwrap_or(true) {
        if let Ok(ex) = post(app, "browse", json!({"browseId": "FEmusic_explore"}), "", require_auth).await {
            home_collect(&ex, &mut out, &mut titles);
        }
    }
    Ok(Value::Array(out))
}

// Keep the original landscape crop. last_thumb normalizes album art to a square.
fn artist_banner(header: Option<&Value>) -> String {
    let Some(header) = header else { return String::new() };
    ["background", "banner", "foregroundThumbnail", "thumbnail"]
        .iter()
        .filter_map(|key| header.get(*key).and_then(first_thumbs))
        .flatten()
        .filter_map(|image| {
            let width = image.get("width")?.as_u64()?;
            let height = image.get("height")?.as_u64()?;
            let url = image.get("url")?.as_str()?;
            (height > 0 && width > height && !url.is_empty()).then(|| (width, url.to_owned()))
        })
        .max_by_key(|(width, _)| *width)
        .map(|(_, url)| url)
        .unwrap_or_default()
}

#[test]
fn artist_banner_preserves_widest_landscape() {
    let header = json!({
        "thumbnail": {"thumbnails": [{"width": 2048, "height": 2048, "url": "avatar"}]},
        "background": {"musicThumbnailRenderer": {"thumbnail": {"thumbnails": [
            {"width": 1920, "height": 720, "url": "https://lh3.googleusercontent.com/a=w1920-h720"},
            {"width": 640, "height": 240, "url": "small"}
        ]}}}
    });
    assert_eq!(artist_banner(Some(&header)), "https://lh3.googleusercontent.com/a=w1920-h720");
    assert!(artist_banner(Some(&json!({"thumbnail": header["thumbnail"]}))).is_empty());
    assert!(artist_banner(None).is_empty());
}

pub mod subscription;
pub mod collection;
pub mod discovery;

/// Sanatçı sayfası. (Kotlin artist)
pub async fn artist(app: &App, id: &str) -> Result<Value, String> {
    let revision = app.account.rev();
    let r = post(app, "browse", json!({"browseId": id}), "", false).await?;
    let head = subscription::header(&r);
    let subscription = if app.account.logged_in() && app.account.rev() == revision && !logged_out(&r) {
        head.as_ref().and_then(|h| subscription::state(h, revision))
    } else {
        None
    };
    let name = {
        let n = text(head.as_ref().and_then(|h| h.get("title")));
        if n.is_empty() {
            "sanatçı".to_string()
        } else {
            n
        }
    };
    let mut songs = Vec::new();
    let mut all_id: Option<String> = None;
    let mut songs_title = String::new();
    if let Some(shelf) = first(&r, "musicShelfRenderer") {
        songs_title = text(shelf.get("title"));
        for it in all(&shelf, "musicResponsiveListItemRenderer") {
            if let Some(s) = song_of(&it) {
                let mut o = s.ui_json();
                o["artistIds"] = json!([id]);
                if let Some(m) = o.as_object_mut() {
                    m.insert("views".into(), json!(views_of(&it)));
                    m.insert("album".into(), json!(album_of(&it)));
                }
                songs.push(o);
            }
        }
        all_id = first(shelf.get("title").unwrap_or(&Value::Null), "browseEndpoint")
            .and_then(|b| {
                b.get("browseId")
                    .and_then(|x| x.as_str())
                    .map(|s| s.to_string())
            })
            .filter(|s| s.starts_with("VL"))
            .map(|s| s.trim_start_matches("VL").to_string());
    }
    let mut lists = Vec::new();
    let mut shelves = Vec::new();
    for shf in all(&r, "musicCarouselShelfRenderer") {
        let title = text(
            first(&shf, "musicCarouselShelfBasicHeaderRenderer")
                .as_ref()
                .and_then(|h| h.get("title")),
        );
        let contents = match shf.get("contents").and_then(|x| x.as_array()) {
            Some(c) => c.clone(),
            None => continue,
        };
        let mut items = Vec::new();
        let mut wide = false;
        for c in &contents {
            let tw = match c.get("musicTwoRowItemRenderer") {
                Some(t) => t,
                None => continue,
            };
            if tw
                .get("aspectRatio")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .contains("16_9")
            {
                wide = true;
            }
            if let Some(cardv) = card(tw, true) {
                // Mobilde albüm başlığı altında yalnız gerçek albümler (MPRE);
                // "Bulunduğu listeler" gibi VL rafları buraya karışmaz.
                if cardv.get("kind").and_then(|x| x.as_str()) == Some("album") {
                    lists.push(cardv.clone());
                }
                items.push(cardv);
            }
        }
        if !title.is_empty() && !items.is_empty() {
            shelves.push(json!({"title": title, "wide": wide, "items": items}));
        }
    }
    // Discography: raf başlığı moreContentButton uç noktaları tam listeyi verir
    // (önizleme rafı yalnız 10'ar öğe). MPAD+UC… + params ile browse; gridRenderer
    // içindeki tüm musicTwoRowItemRenderer'lar (20 albüm / 17 single, continuation yok).
    {
        let mut disco_seen = std::collections::HashSet::new();
        for shf in all(&r, "musicCarouselShelfRenderer") {
            let shelf_title = text(
                first(&shf, "musicCarouselShelfBasicHeaderRenderer")
                    .as_ref()
                    .and_then(|h| h.get("title")),
            );
            // TR: "Albümler" / "Single'lar ve EP'ler"; EN: "Albums" / "Singles".
            let low = shelf_title.to_lowercase();
            let want = low.starts_with("alb") || low.starts_with("single") || low.starts_with("tekli");
            if !want { continue; }
            let Some(btn) = first(&shf, "moreContentButton") else { continue; };
            let be = first(&btn, "browseEndpoint");
            let (bid, params) = match be.as_ref() {
                Some(b) => (
                    b.get("browseId").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    b.get("params").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                ),
                None => continue,
            };
            if bid.is_empty() || params.is_empty() { continue; }
            let key = format!("{bid}|{params}");
            if !disco_seen.insert(key) { continue; }
            if let Ok(page) = post(app, "browse", json!({"browseId": bid, "params": params}), "", false).await {
                let mut full: Vec<Value> = Vec::new();
                for it in all(&page, "musicTwoRowItemRenderer") {
                    if let Some(c) = card(&it, true) {
                        if c.get("kind").and_then(|x| x.as_str()) == Some("album") {
                            full.push(c);
                        }
                    }
                }
                if !full.is_empty() {
                    // Masaüstü raflarındaki aynı başlıklı önizlemeyi tam listeyle değiştir.
                    let mut replaced = false;
                    for sh2 in shelves.iter_mut() {
                        if sh2.get("title").and_then(|x| x.as_str()) == Some(shelf_title.as_str()) {
                            sh2["items"] = json!(full);
                            replaced = true;
                            break;
                        }
                    }
                    if !replaced {
                        shelves.push(json!({"title": shelf_title.clone(), "wide": false, "items": full}));
                    }
                }
            }
        }
        // Mobil liste: albümler + single'lar (başlıklarıyla birlikte).
        lists = shelves.iter().filter(|x| {
            let t = x.get("title").and_then(|v| v.as_str()).unwrap_or("").to_lowercase();
            t.starts_with("alb") || t.starts_with("single") || t.starts_with("tekli")
        }).flat_map(|x| {
            let t = x.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
            x.get("items").and_then(|v| v.as_array()).cloned().unwrap_or_default().into_iter().map(move |mut it| {
                if let Some(m) = it.as_object_mut() { m.insert("shelf".into(), json!(t.clone())); }
                it
            }).collect::<Vec<_>>()
        }).collect();
    }
    let subs = text(
        first(
            head.as_ref()
                .and_then(|h| h.get("subscriptionButton"))
                .unwrap_or(&Value::Null),
            "subscriberCountText",
        )
        .as_ref(),
    );
    let monthly = text(head.as_ref().and_then(|h| h.get("monthlyListenerCount")));
    let radio_id = first(
        head.as_ref()
            .and_then(|h| h.get("startRadioButton"))
            .unwrap_or(&Value::Null),
        "watchEndpoint",
    )
    .and_then(|w| {
        w.get("playlistId")
            .and_then(|x| x.as_str())
            .map(|s| s.to_string())
    })
    .unwrap_or_default();
    let shuffle_id = first(
        head.as_ref()
            .and_then(|h| h.get("playButton"))
            .unwrap_or(&Value::Null),
        "watchEndpoint",
    )
    .and_then(|w| {
        w.get("playlistId")
            .and_then(|x| x.as_str())
            .map(|s| s.to_string())
    })
    .unwrap_or_default();
    let lists_title = all(&r, "musicCarouselShelfRenderer")
        .first()
        .map(|it| {
            text(
                first(it, "musicCarouselShelfBasicHeaderRenderer")
                    .as_ref()
                    .and_then(|h| h.get("title")),
            )
        })
        .unwrap_or_default();
    Ok(json!({
        "name": name,
        "thumb": last_thumb(head.as_ref()),
        "songs": songs,
        "songsTitle": songs_title,
        "listsTitle": lists_title,
        "lists": lists,
        "all": all_id,
        "banner": artist_banner(head.as_ref()),
        "subscription": subscription,
        "subs": subs,
        "monthly": monthly,
        "radio": radio_id,
        "shuffle": shuffle_id,
        "shelves": shelves,
    }))
}

fn views_of(r: &Value) -> String {
    let re =
        regex_lite::Regex::new("(?i)(oynatma|görüntüleme|izlenme|dinlenme|plays?|views?)").ok();
    let re = match re {
        Some(r) => r,
        None => return String::new(),
    };
    flex_texts(r)
        .into_iter()
        .skip(1)
        .flat_map(|t| {
            t.split(" • ")
                .map(|s| s.trim().to_string())
                .collect::<Vec<_>>()
        })
        .find(|t| re.is_match(t))
        .unwrap_or_default()
}

fn album_of(r: &Value) -> String {
    let t = flex_texts(r);
    if t.len() >= 4 {
        t.last().unwrap().trim().to_string()
    } else {
        String::new()
    }
}

/// Tümü araması. (Kotlin searchAll)
pub async fn search_all(app: &App, q: &str) -> Result<Value, String> {
    let r = post(app, "search", json!({"query": q}), "", false).await?;
    let mut out = Map::new();
    let mut seen: HashSet<String> = HashSet::new();
    if let Some(c) = first(&r, "musicCardShelfRenderer") {
        let mut top = Map::new();
        top.insert("title".into(), json!(text(c.get("title"))));
        top.insert("sub".into(), json!(text(c.get("subtitle"))));
        top.insert("thumb".into(), json!(last_thumb(c.get("thumbnail"))));
        let tap = c.get("onTap");
        let bid = tap
            .and_then(|t| first(t, "browseEndpoint"))
            .and_then(|b| {
                b.get("browseId")
                    .and_then(|x| x.as_str())
                    .map(|s| s.to_string())
            })
            .unwrap_or_default();
        let vid = tap
            .and_then(|t| first(t, "watchEndpoint"))
            .and_then(|w| {
                w.get("videoId")
                    .and_then(|x| x.as_str())
                    .map(|s| s.to_string())
            })
            .unwrap_or_default();
        if bid.starts_with("UC") {
            top.insert("kind".into(), json!("artist"));
            top.insert("id".into(), json!(bid));
            top.insert("artist".into(), json!(bid));
            seen.insert(bid);
        } else if !vid.is_empty() {
            top.insert("kind".into(), json!("song"));
            let s = Song {
                id: format!("yt:{vid}"),
                title: top
                    .get("title")
                    .and_then(|x| x.as_str())
                    .unwrap_or("?")
                    .to_string(),
                artist: top
                    .get("sub")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .split(" • ")
                    .nth(1)
                    .map(|s| s.trim().to_string())
                    .unwrap_or_default(),
                album: String::new(),
                duration_sec: 0,
                thumb: {
                    let t = top
                        .get("thumb")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string();
                    if t.is_empty() {
                        video_thumb(&vid)
                    } else {
                        t
                    }
                },
                file: None,
                added_at: now_ms(),
                liked: false,
                played_at: 0,
                plays: 0,
            video: cfg!(target_os = "android") && is_music_video(&c),
            };
            seen.insert(s.id.clone());
            top.insert("song".into(), s.ui_json());
        }
        if let Some(btns) = c.get("buttons").and_then(|x| x.as_array()) {
            for b in btns {
                let br = match b.get("buttonRenderer") {
                    Some(b) => b,
                    None => continue,
                };
                let icon = br
                    .get("icon")
                    .and_then(|i| i.get("iconType"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("");
                let pl = first(br, "watchPlaylistEndpoint")
                    .and_then(|w| {
                        w.get("playlistId")
                            .and_then(|x| x.as_str())
                            .map(|s| s.to_string())
                    })
                    .or_else(|| {
                        first(br, "watchEndpoint").and_then(|w| {
                            w.get("playlistId")
                                .and_then(|x| x.as_str())
                                .map(|s| s.to_string())
                        })
                    })
                    .unwrap_or_default();
                if pl.is_empty() {
                    continue;
                }
                if icon.contains("SHUFFLE") {
                    top.insert("shuffle".into(), json!(pl));
                } else if icon.contains("MIX") || icon.contains("RADIO") {
                    top.insert("radio".into(), json!(pl));
                }
            }
        }
        let mut songs = Vec::new();
        for li in all(
            c.get("contents").unwrap_or(&Value::Null),
            "musicResponsiveListItemRenderer",
        ) {
            if let Some(s) = song_of(&li) {
                #[cfg(not(target_os = "android"))]
                let s = {
                    let mut song = s;
                    if top.get("kind").is_some() && !seen.insert(song.id.clone()) {
                        continue;
                    }
                    if song.artist.is_empty() && top.get("kind").and_then(Value::as_str) == Some("artist") {
                        song.artist = text(c.get("title"));
                    }
                    song
                };
                let mut o = s.ui_json();
                o["artistIds"] = collection::artist_ids(&li);
                if let Some(m) = o.as_object_mut() {
                    let sub = flex_texts(&li)
                        .into_iter()
                        .skip(1)
                        .filter(|t| !t.is_empty())
                        .collect::<Vec<_>>()
                        .join(" • ");
                    m.insert("sub".into(), json!(sub));
                }
                songs.push(o);
            }
        }
        top.insert("songs".into(), json!(songs));
        if top.contains_key("kind") {
            out.insert("top".into(), Value::Object(top));
        }
    }
    let mut items = Vec::new();
    let section = first(&r, "sectionListRenderer");
    for li in all(
        section.as_ref().unwrap_or(&Value::Null),
        "musicResponsiveListItemRenderer",
    ) {
        // Use the same typed rows as filtered search. In particular, MPRE
        // albums must not become playable songs with an empty id.
        let Some(row) = search_row(&li) else { continue };
        let Some(key) = row.get("id").or_else(|| row.get("list")).and_then(Value::as_str) else { continue };
        if !key.is_empty() && seen.insert(key.to_owned()) {
            items.push(row);
        }
    }
    if let Some(query) = discovery::correction(&r) {
        out.insert("correction".into(), json!(query));
    }
    out.insert("items".into(), Value::Array(items));
    Ok(Value::Object(out))
}

/// Arama filtresi → YouTube Music `params`. Boş/geçersiz params'ı sunucu
/// sessizce yok sayar ve karışık sonuç döner; bu yüzden her filtre sabittir.
fn search_params(filter: &str) -> Option<&'static str> {
    match filter {
        "songs" => Some("EgWKAQIIAWoMEA4QChADEAQQCRAF"),
        "videos" => Some("EgWKAQIQAWoMEA4QChADEAQQCRAF"),
        "albums" => Some("EgWKAQIYAWoMEA4QChADEAQQCRAF"),
        "artists" => Some("EgWKAQIgAWoMEA4QChADEAQQCRAF"),
        "playlists" => Some("EgWKAQIoAWoMEA4QChADEAQQCRAF"),
        _ => None,
    }
}

/// Tek arama satırı: şarkı / sanatçı / liste / albüm.
fn search_row(li: &Value) -> Option<Value> {
    let sub = flex_texts(li)
        .into_iter()
        .skip(1)
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(" • ");
    let thumb = last_thumb(li.get("thumbnail"));
    let vid = li
        .get("playlistItemData")
        .and_then(|x| x.get("videoId"))
        .and_then(|x| x.as_str())
        .unwrap_or("");
    if !vid.is_empty() {
        if let Some(s) = song_of(li) {
            let mut o = s.ui_json();
            o["artistIds"] = collection::artist_ids(li);
            if let Some(m) = o.as_object_mut() {
                m.insert("kind".into(), json!("song"));
                m.insert("sub".into(), json!(sub));
            }
            return Some(o);
        }
    }
    let title = flex_texts(li).into_iter().next().filter(|t| !t.is_empty())?;
    let be = li
        .get("navigationEndpoint")
        .and_then(|n| n.get("browseEndpoint"))?;
    let bid = be.get("browseId").and_then(|x| x.as_str()).unwrap_or("");
    let mut o = json!({"title": title, "sub": sub, "thumb": thumb, "artist": sub});
    if bid.starts_with("UC") {
        o["kind"] = json!("artist");
        o["id"] = json!(bid);
        o["artist"] = json!(bid);
    } else if bid.starts_with("VL") {
        o["kind"] = json!("list");
        o["list"] = json!(bid.trim_start_matches("VL"));
    } else if bid.starts_with("MPRE") {
        // Albüm: openYt MPRE kimliğini albüm sayfası olarak açar.
        o["kind"] = json!("list");
        o["list"] = json!(bid);
    } else {
        return None;
    }
    Some(o)
}

#[test]
fn album_rows_have_a_navigation_target() {
    let row = json!({
        "flexColumns": [{"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text":"Album"}]}}}],
        "navigationEndpoint": {"browseEndpoint":{"browseId":"MPRE123"}}
    });
    let item = search_row(&row).unwrap();
    assert_eq!(item["kind"], "list");
    assert_eq!(item["list"], "MPRE123");
}

/// Albüm sayfası (MPRE…): ad + şarkılar.
fn album_artist(header: Option<&Value>) -> String {
    let Some(h) = header else { return String::new() };
    let mut names = Vec::new();
    for field in ["straplineTextOne", "subtitle", "longBylineText", "shortBylineText"] {
        if let Some(runs) = h.pointer(&format!("/{field}/runs")).and_then(Value::as_array) {
            for run in runs {
                let artist = run.pointer("/navigationEndpoint/browseEndpoint/browseId")
                    .and_then(Value::as_str).is_some_and(|id| id.starts_with("UC"));
                let name = run.get("text").and_then(Value::as_str).unwrap_or("").trim();
                if artist && !name.is_empty() && !names.contains(&name) { names.push(name); }
            }
        }
        if !names.is_empty() { return names.join(", "); }
    }
    for field in ["straplineTextOne", "shortBylineText", "longBylineText", "subtitle"] {
        let line = text(h.get(field));
        for part in line.split(['•', '·']).map(str::trim) {
            if !part.is_empty() && !is_kind_token(part) && !is_dur_token(part)
                && !is_views_token(part) && !part.chars().all(|ch| ch.is_ascii_digit())
                && !matches!(part, "—" | "-" | "Album" | "Albüm") {
                return part.to_owned();
            }
        }
    }
    String::new()
}

fn album_track(mut song: Song, artist: &str, cover: &str) -> Song {
    if matches!(song.artist.trim(), "" | "—" | "-") || is_views_token(&song.artist) {
        song.artist = artist.to_owned();
    }
    if !song.video && !cover.is_empty() &&
        (song.thumb.is_empty() || crate::thumbs::is_video_thumb(&song.thumb)) {
        song.thumb = cover.to_owned();
    }
    song
}

pub async fn album(app: &App, id: &str) -> Result<Value, String> {
    let t0 = std::time::Instant::now();
    let r = post(app, "browse", json!({"browseId": id}), "", false).await?;
    let head = first(&r, "musicResponsiveHeaderRenderer")
        .or_else(|| first(&r, "musicDetailHeaderRenderer"));
    let name = {
        let n = text(head.as_ref().and_then(|h| h.get("title")));
        if n.is_empty() { "albüm".to_string() } else { n }
    };
    let artist = album_artist(head.as_ref());
    let cover = last_thumb(head.as_ref().and_then(|h| h.get("thumbnail")));
    let mut songs = Vec::new();
    for it in all(&r, "musicResponsiveListItemRenderer") {
        if let Some(s) = song_of(&it) {
            let s = album_track(s, &artist, &cover);
            songs.push(s.ui_json());
        }
    }
    println!(
        "FLUX albüm: {} · {} şarkı · {} ms",
        name,
        songs.len(),
        t0.elapsed().as_millis()
    );
    if songs.is_empty() {
        return Err("albüm boş ya da açılamadı".into());
    }
    Ok(json!({"name": name, "songs": songs}))
}

/// Basit arama (video listesi). (Kotlin Yt.search)
pub async fn search(app: &App, q: &str, filter: &str) -> Result<Value, String> {
    let t0 = std::time::Instant::now();
    if search_params(filter).is_some() {
        let mut body = json!({"query": q});
        body["params"] = json!(search_params(filter).unwrap_or(""));
        match post(app, "search", body, "", false).await {
            Ok(r) => {
                let out: Vec<Value> = all(&r, "musicResponsiveListItemRenderer")
                    .iter()
                    .filter_map(search_row)
                    .collect();
                println!(
                    "FLUX arama [{}]: “{}” · {} sonuç · {} ms",
                    filter,
                    q,
                    out.len(),
                    t0.elapsed().as_millis()
                );
                if !out.is_empty() {
                    return Ok(Value::Array(out));
                }
            }
            Err(e) => println!("FLUX arama hatası [{}]: {e}", filter),
        }
        // Şarkı filtresi boşsa eski yola (yt-dlp) düş.
        if filter != "songs" {
            return Ok(Value::Array(Vec::new()));
        }
    }
    let entries = extract::search(q, 30).await?;
    let arr: Vec<Value> = entries
        .iter()
        .map(|e| {
            Song {
                id: format!("yt:{}", e.id),
                title: e.title.clone(),
                artist: e.artist.clone(),
                album: String::new(),
                duration_sec: e.dur,
                thumb: {
                    let t = fix_thumb(&e.thumb);
                    if t.is_empty() {
                        video_thumb(&e.id)
                    } else {
                        t
                    }
                },
                file: None,
                added_at: now_ms(),
                liked: false,
                played_at: 0,
                plays: 0,
            video: false,
            }
            .ui_json()
        })
        .collect();
    let _ = app;
    Ok(Value::Array(arr))
}

/// Bağlantıdan liste/şarkı içe al. (Kotlin Yt.importLink)
pub async fn import_link(url: &str) -> Result<Value, String> {
    let (name, entries) = extract::playlist(url, 500).await?;
    let songs: Vec<Value> = entries
        .iter()
        .map(|e| {
            Song {
                id: format!("yt:{}", e.id),
                title: e.title.clone(),
                artist: e.artist.clone(),
                album: String::new(),
                duration_sec: e.dur,
                thumb: fix_thumb(&e.thumb),
                file: None,
                added_at: now_ms(),
                liked: false,
                played_at: 0,
                plays: 0,
            video: false,
            }
            .ui_json()
        })
        .collect();
    Ok(json!({"name": name, "songs": songs}))
}

/// Çalınacak ses akış adresi (yt-dlp). Sonuç kısa süreliğine önbelleğe alınır:
/// aynı parçaya dönüş ve sıradaki parça önceden çözüldüğünde (prefetch) yt-dlp
/// yeniden çalışmaz, geçiş anında olur.
/// Aynı parçaya eşzamanlı çözümlemeleri tek uçuşta birleştir: ısınma (warm)
/// ile tıklama çözümü çakışırsa ikinci istek önbellek sonucunu bekler,
/// visitorData/sayfa + player + yoklama iki kez gitmez.
fn flight_lock(key: &str) -> std::sync::Arc<tokio::sync::Mutex<()>> {
    static MAP: OnceLock<Mutex<HashMap<String, std::sync::Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    let m = MAP.get_or_init(|| Mutex::new(HashMap::new()));
    let mut g = m.lock().unwrap();
    if g.len() > 512 {
        g.clear();
    }
    g.entry(key.to_string())
        .or_insert_with(|| std::sync::Arc::new(tokio::sync::Mutex::new(())))
        .clone()
}

pub async fn audio_url(video_id: &str, high: bool) -> Result<String, String> {
    let key = format!("{video_id}|{high}");
    let lock = flight_lock(&key);
    let _g = lock.lock().await;
    audio_url_inner(video_id, high).await
}

async fn audio_url_inner(video_id: &str, high: bool) -> Result<String, String> {
    #[cfg(target_os = "android")]
    {
        let _ = high;
        // Android has one expiry and invalidation authority in YtResolver.
        let id = video_id.to_owned();
        let result = tokio::task::spawn_blocking(move || crate::mobile::resolve_playback(&id))
            .await.ok().flatten();
        return match result {
            Some(value) if value == "LOGIN_REQUIRED" => Err(value),
            Some(url) => Ok(url),
            None => Err("YouTube akışı çözülemedi".to_owned()),
        };
    }
    #[allow(unreachable_code)]
    {
        if let Some(u) = cache_get(video_id, high) {
            return Ok(u);
        }
        #[cfg(all(test, windows))]
        if let Some(fixture) = video_id.strip_prefix("fixture-") {
            let (port, track) = fixture.split_once('-').unwrap();
            let base = format!("http://127.0.0.1:{}", port.parse::<u16>().unwrap());
            let body = reqwest::Client::builder().no_proxy().build().unwrap()
                .get(format!("{base}/resolve/{track}")).send().await.unwrap()
                .bytes().await.unwrap();
            assert_eq!(body.len(), 4096);
            let url = format!("{base}/silent.wav");
            cache_put(video_id, high, &url);
            return Ok(url);
        }
        let t0 = std::time::Instant::now();
        // Hızlı yol: Innertube VISIONOS + sayfadan visitorData (Android ile aynı,
        // PC'de 12.2026'da doğrulandı). yt-dlp başlatma maliyetini atlar.
        // Başarısız olursa aşağıdaki yt-dlp yoluna düşülür.
        match visionos_audio_url(video_id, high).await {
            Ok(u) => {
                println!(
                    "FLUX çözümleme bitti: {video_id} · {} ms",
                    t0.elapsed().as_millis()
                );
                cache_put(video_id, high, &u);
                return Ok(u);
            }
            Err(e) if e.contains("LOGIN_REQUIRED") => return Err(e),
            Err(_) => {}
        }
        let url = format!("https://www.youtube.com/watch?v={video_id}");
        let stream = extract::audio_url(&url, high).await?;
        cache_put(video_id, high, &stream);
        Ok(stream)
    }
}

/// Kotlin `Yt.forget(videoId)`: başarısız çalmadan sonra o parçanın önbelleğini temizle.
pub fn forget_audio(video_id: &str) {
    audio_cache().lock().unwrap().remove(video_id);
    let prefix = format!("{video_id}@");
    video_cache().lock().unwrap().retain(|key, _| !key.starts_with(&prefix));
}

/// Video içerikli parça için görüntü + (gerekirse ayrı) ses akışı (yt-dlp).
/// Çözülemezse hata döner; çağıran ses akışına düşer (kapak gösterilir).
pub async fn video_streams(video_id: &str, max_height: u32) -> Result<(String, Option<String>), String> {
    let h = if max_height == 0 { 720 } else { max_height };
    let cache_id = format!("{video_id}@{h}");
    let key = format!("{cache_id}|video");
    let lock = flight_lock(&key);
    let _g = lock.lock().await;
    if let Some(v) = video_cache_get(&cache_id) {
        return Ok(v);
    }
    // Hızlı yol: VISIONOS player yanıtı video + ses adresini tek istekte verir
    // (yt-dlp başlatma maliyeti yok). Olmazsa yt-dlp yoluna düşülür.
    let t0 = Instant::now();
    match visionos_video_urls(video_id, h).await {
        Ok(s) => {
            println!(
                "FLUX video çözümleme bitti: {video_id} · {} ms",
                t0.elapsed().as_millis()
            );
            cache_put_video(&cache_id, &s);
            return Ok(s);
        }
        Err(e) if e.contains("LOGIN_REQUIRED") => return Err(e),
        Err(_) => {}
    }
    let page = format!("https://www.youtube.com/watch?v={video_id}");
    let streams = extract::video_urls(&page, h).await?;
    cache_put_video(&cache_id, &streams);
    Ok(streams)
}

const VISIONOS_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";
const YT_PLAYER_KEY: &str = "AIzaSyA8eiZmM1FaDVjRy-df2KTyQ_vz_yYM39w";

/// visitorData önbelleği: değer ziyaretçiye bağlıdır, videoya değil; sayfa
/// istemi (~300-600 ms) parça başına yeniden yapılmaz. 10 dk TTL; VISIONOS
/// reddederse bir kez taze değerle yeniden denenir (aşağıda).
fn vd_cache() -> &'static Mutex<Option<(String, Instant)>> {
    static C: OnceLock<Mutex<Option<(String, Instant)>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(None))
}

fn vd_cached() -> Option<String> {
    let g = vd_cache().lock().unwrap();
    match &*g {
        Some((vd, at)) if at.elapsed() < Duration::from_secs(1800) => Some(vd.clone()),
        _ => None,
    }
}

fn vd_store(vd: &str) {
    *vd_cache().lock().unwrap() = Some((vd.to_string(), Instant::now()));
}

fn vd_clear() {
    *vd_cache().lock().unwrap() = None;
}

/// Desktop only. Android audio uses YtResolver and video fetches on demand.
#[cfg(not(target_os = "android"))]
pub async fn prewarm_visitor_data() {
    if vd_cached().is_none() {
        if let Some(vd) = fetch_visitor_data("dQw4w9WgXcQ").await {
            vd_store(&vd);
        }
    }
}

/// Sayfadan taze `visitorData` al (VISIONOS bot duvarına takılmasın diye).
/// Çerez kullanılmaz; PC'de 12.2026'da doğrulandı.
async fn fetch_visitor_data(video_id: &str) -> Option<String> {
    let url = format!("https://music.youtube.com/watch?v={video_id}");
    let req = net::client()
        .get(&url)
        .header("User-Agent", VISIONOS_UA)
        .header("Accept-Language", "en-US,en;q=0.9");
    let html = tokio::time::timeout(Duration::from_secs(15), req.send())
        .await
        .ok()?
        .ok()?
        .text()
        .await
        .ok()?;
    let re = regex_lite::Regex::new(r#"\"visitorData\"\s*:\s*\"([^\"]+)\""#).ok()?;
    re.captures(&html).map(|c| c[1].to_string())
}

/// Innertube VISIONOS istemcisiyle en yüksek bitrate'li ses adresi.
/// `high` true ise en yüksek bitrate; değilse ~128k altı en küçük yeterli akış
/// (yt-dlp'nin düşük kalite seçimine yakın). Adres Range ile yoklanır;
/// 206/200 değilse reddedilir (kota 403'ü erken yakala).
async fn visionos_audio_url(video_id: &str, high: bool) -> Result<String, String> {
    match visionos_audio_url_once(video_id, high, false).await {
        Ok(u) => Ok(u),
        Err(e) if e.contains("LOGIN_REQUIRED") => Err(e),
        Err(e) => {
            // Önbellekteki visitorData bayatlamış olabilir: bir kez taze sayfayla dene.
            vd_clear();
            visionos_audio_url_once(video_id, high, true).await.map_err(|_| e)
        }
    }
}

async fn visionos_player(video_id: &str, fresh: bool) -> Result<Value, String> {
    let vd = if fresh {
        let v = fetch_visitor_data(video_id)
            .await
            .ok_or_else(|| "visitorData alınamadı".to_string())?;
        vd_store(&v);
        v
    } else {
        match vd_cached() {
            Some(v) => v,
            None => {
                let v = fetch_visitor_data(video_id)
                    .await
                    .ok_or_else(|| "visitorData alınamadı".to_string())?;
                vd_store(&v);
                v
            }
        }
    };
    let body = json!({
        "context": {"client": {
            "clientName": "VISIONOS",
            "clientVersion": "1.02",
            "deviceMake": "Apple",
            "deviceModel": "RealityDevice17,1",
            "userAgent": VISIONOS_UA,
            "osName": "visionOS",
            "osVersion": "26.5.23O471",
            "hl": "en",
            "gl": "US",
            "visitorData": vd
        }},
        "videoId": video_id,
        "playbackContext": {"contentPlaybackContext": {"vis": 0, "splay": false}},
        "racyCheckOk": true,
        "contentCheckOk": true
    });
    let url = format!("https://www.youtube.com/youtubei/v1/player?key={YT_PLAYER_KEY}&prettyPrint=false");
    let req = net::client()
        .post(&url)
        .header("Content-Type", "application/json")
        .header("User-Agent", VISIONOS_UA)
        .header("X-YouTube-Client-Name", "101")
        .header("X-YouTube-Client-Version", "1.02")
        .header("X-Goog-Visitor-Id", &vd)
        .header("Origin", "https://www.youtube.com")
        .header("Referer", "https://www.youtube.com/")
        .json(&body);
    let v: Value = tokio::time::timeout(Duration::from_secs(15), req.send())
        .await
        .map_err(|_| "VISIONOS zaman aşımı".to_string())?
        .map_err(|e| format!("VISIONOS hata: {e}"))?
        .json()
        .await
        .map_err(|e| format!("VISIONOS JSON: {e}"))?;
    let status = v
        .get("playabilityStatus")
        .and_then(|p| p.get("status"))
        .and_then(|x| x.as_str())
        .unwrap_or("?");
    if status != "OK" {
        return Err(format!("VISIONOS durum: {status}"));
    }
    if v.get("streamingData").is_none() {
        return Err("VISIONOS streamingData yok".to_string());
    }
    Ok(v)
}

async fn visionos_audio_url_once(video_id: &str, high: bool, fresh: bool) -> Result<String, String> {
    let v = visionos_player(video_id, fresh).await?;
    let sd = v.get("streamingData").unwrap();
    let mut best: Option<(i64, String)> = None;
    let mut low: Option<(i64, String)> = None;
    for key in ["adaptiveFormats", "formats"] {
        if let Some(arr) = sd.get(key).and_then(|x| x.as_array()) {
            for f in arr {
                let mime = f.get("mimeType").and_then(|x| x.as_str()).unwrap_or("");
                let u = f.get("url").and_then(|x| x.as_str()).unwrap_or("");
                if !mime.starts_with("audio") || u.is_empty() {
                    continue;
                }
                let br = f.get("bitrate").and_then(|x| x.as_i64()).unwrap_or(0);
                if best.as_ref().map_or(true, |(b, _)| br > *b) {
                    best = Some((br, u.to_string()));
                }
                if low.as_ref().map_or(true, |(b, _)| br < *b) {
                    low = Some((br, u.to_string()));
                }
            }
        }
    }
    let chosen = if high { best } else { low };
    let u = chosen.map(|(_, s)| s).ok_or_else(|| "ses formatı yok".to_string())?;
    // Hız: adresi oynatma öncesi doğrulamıyoruz; bozuksa mpv hatası +
    // mevcut yeniden deneme yolu devreye girer. Bu, bir ağ round-trip'i kazandırır.
    Ok(u)
}

/// VISIONOS player yanıtından video + ses adresleri (mp4/avc1 tercih edilir).
async fn visionos_video_urls(video_id: &str, max_height: u32) -> Result<(String, Option<String>), String> {
    let res = match visionos_player(video_id, false).await {
        Ok(v) => Ok(v),
        Err(e) => {
            vd_clear();
            visionos_player(video_id, true).await.map_err(|_| e)
        }
    };
    let v = res?;
    let sd = v.get("streamingData").unwrap();
    let h = if max_height == 0 { 720 } else { max_height };
    let mut best: Option<(i64, i64, String)> = None; // (uygunluk, puan, url)
    let mut audio: Option<(i64, String)> = None;
    if let Some(arr) = sd.get("adaptiveFormats").and_then(|x| x.as_array()) {
        for f in arr {
            let mime = f.get("mimeType").and_then(|x| x.as_str()).unwrap_or("");
            let u = f.get("url").and_then(|x| x.as_str()).unwrap_or("");
            if u.is_empty() {
                continue;
            }
            if mime.starts_with("video/") {
                let fh = f.get("height").and_then(|x| x.as_i64()).unwrap_or(0);
                if fh <= 0 {
                    continue;
                }
                // avc1 + mp4 mpv'de en sorunsuz; diğerleri daha düşük puan.
                let codec = f.get("mimeType").and_then(|x| x.as_str()).unwrap_or("");
                let mp4 = codec.contains("mp4");
                let avc = codec.contains("avc1");
                let score = fh * 10 + if mp4 { 4 } else { 0 } + if avc { 2 } else { 0 };
                let fits = if fh <= h as i64 { 1 } else { 0 };
                let cand = (fits, score, u.to_string());
                if best.as_ref().map_or(true, |(bf, bs, _)| (cand.0, cand.1) > (*bf, *bs)) {
                    best = Some(cand);
                }
            } else if mime.starts_with("audio/") {
                let br = f.get("bitrate").and_then(|x| x.as_i64()).unwrap_or(0);
                let score = br + if mime.contains("mp4") { 20_000 } else { 0 };
                if audio.as_ref().map_or(true, |(b, _)| score > *b) {
                    audio = Some((score, u.to_string()));
                }
            }
        }
    }
    if best.is_none() {
        if let Some(arr) = sd.get("formats").and_then(|x| x.as_array()) {
            for f in arr {
                let mime = f.get("mimeType").and_then(|x| x.as_str()).unwrap_or("");
                let u = f.get("url").and_then(|x| x.as_str()).unwrap_or("");
                let fh = f.get("height").and_then(|x| x.as_i64()).unwrap_or(0);
                if !mime.starts_with("video/") || u.is_empty() || fh <= 0 {
                    continue;
                }
                let fits = if fh <= h as i64 { 1 } else { 0 };
                let cand = (fits, fh, u.to_string());
                if best.as_ref().map_or(true, |(bf, bs, _)| (cand.0, cand.1) > (*bf, *bs)) {
                    best = Some(cand);
                }
            }
        }
    }
    let (_, _, vurl) = best.ok_or_else(|| "video formatı yok".to_string())?;
    let aurl = audio.map(|(_, u)| u);
    // Hız: adresleri oynatma öncesi doğrulamıyoruz; bozuk URL olursa
    // mpv hatası + mevcut yeniden deneme yolu devreye girer.
    Ok((vurl, aurl))
}

struct CachedStream {
    url: String,
    high: bool,
    at: Instant,
    ttl: Duration,
}

fn audio_cache() -> &'static Mutex<HashMap<String, CachedStream>> {
    static C: OnceLock<Mutex<HashMap<String, CachedStream>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

struct CachedVideo {
    video: String,
    audio: Option<String>,
    at: Instant,
    ttl: Duration,
}

fn video_cache() -> &'static Mutex<HashMap<String, CachedVideo>> {
    static C: OnceLock<Mutex<HashMap<String, CachedVideo>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

fn video_cache_get(video_id: &str) -> Option<(String, Option<String>)> {
    let c = video_cache().lock().unwrap();
    let e = c.get(video_id)?;
    if e.at.elapsed() < e.ttl {
        Some((e.video.clone(), e.audio.clone()))
    } else {
        None
    }
}

fn cache_put_video(video_id: &str, streams: &(String, Option<String>)) {
    let mut ttl = stream_ttl(&streams.0);
    let audio_ttl = streams
        .1
        .as_deref()
        .map(stream_ttl)
        .unwrap_or(ttl);
    if ttl.is_zero() || audio_ttl.is_zero() {
        return;
    }
    if audio_ttl < ttl {
        ttl = audio_ttl;
    }
    let mut c = video_cache().lock().unwrap();
    if c.len() >= 64 {
        c.retain(|_, e| e.at.elapsed() < e.ttl);
    }
    c.insert(
        video_id.to_string(),
        CachedVideo {
            video: streams.0.clone(),
            audio: streams.1.clone(),
            at: Instant::now(),
            ttl,
        },
    );
}

fn cache_get(video_id: &str, high: bool) -> Option<String> {
    let c = audio_cache().lock().unwrap();
    let e = c.get(video_id)?;
    // Kalite ayarı değiştiyse eski kaydı geçersiz say, yeniden çözülsün.
    if e.high == high && e.at.elapsed() < e.ttl {
        Some(e.url.clone())
    } else {
        None
    }
}

fn cache_put(video_id: &str, high: bool, stream: &str) {
    let ttl = stream_ttl(stream);
    if ttl.is_zero() {
        return;
    }
    let mut c = audio_cache().lock().unwrap();
    if c.len() >= 256 {
        c.retain(|_, e| e.at.elapsed() < e.ttl);
    }
    c.insert(
        video_id.to_string(),
        CachedStream {
            url: stream.to_string(),
            high,
            at: Instant::now(),
            ttl,
        },
    );
}

pub(crate) fn stream_expiry(stream: &str) -> Option<u64> {
    let (_, query) = stream.split_once('?')?;
    query.split('#').next()?.split('&').find_map(|field| field.strip_prefix("expire=")?.parse().ok())
}

/// googlevideo adresinin kendi `expire` alanından güvenli önbellek ömrü çıkar
/// (60 sn pay bırakılır, en çok 6 saat). Alansa yoksa temkinli 30 dk.
fn stream_ttl(stream: &str) -> Duration {
    if let Some(exp) = stream_expiry(stream) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        return Duration::from_secs(exp.saturating_sub(now + 60).min(6 * 3600));
    }
    Duration::from_secs(30 * 60)
}

/// YouTube altyazısından şarkı sözü. (Kotlin captionLyrics)
pub async fn caption_lyrics(app: &App, video_id: &str) -> Option<Value> {
    if video_id.len() != 11 {
        return None;
    }
    let player = post(app, "player", json!({"video_id": video_id}), "", false)
        .await
        .ok()?;
    let tracks = player
        .get("captions")?
        .get("playerCaptionsTracklistRenderer")?
        .get("captionTracks")?
        .as_array()?;
    let track = tracks
        .iter()
        .find(|t| t.get("kind").and_then(|x| x.as_str()) != Some("asr"))
        .or_else(|| tracks.first())?;
    let base = track.get("baseUrl")?.as_str()?.to_string();
    let url = format!("{base}&fmt=json3");
    let raw = net::client()
        .get(&url)
        .header("User-Agent", net::UA)
        .send()
        .await
        .ok()?
        .text()
        .await
        .ok()?;
    let v: Value = serde_json::from_str(&raw).ok()?;
    let events = v.get("events")?.as_array()?;
    let re = regex_lite::Regex::new(r"\s+").ok()?;
    let mut lines = Vec::new();
    for ev in events {
        let segs = match ev.get("segs").and_then(|x| x.as_array()) {
            Some(s) => s,
            None => continue,
        };
        let text: String = segs
            .iter()
            .map(|s| s.get("utf8").and_then(|x| x.as_str()).unwrap_or(""))
            .collect();
        let text = re.replace_all(&text, " ").trim().to_string();
        if text.is_empty() {
            continue;
        }
        let start = ev.get("tStartMs").and_then(|x| x.as_i64()).unwrap_or(-1);
        let end = start
            + ev.get("dDurationMs")
                .and_then(|x| x.as_i64())
                .unwrap_or(3000);
        lines.push(json!({"start": start, "end": end, "text": text}));
    }
    if lines.is_empty() {
        return None;
    }
    lines.sort_by_key(|l| l.get("start").and_then(|x| x.as_i64()).unwrap_or(-1));
    for i in 0..lines.len().saturating_sub(1) {
        let next_start = lines[i + 1].get("start").and_then(|x| x.as_i64()).unwrap_or(-1);
        let cur_end = lines[i].get("end").and_then(|x| x.as_i64()).unwrap_or(-1);
        if next_start >= 0 && cur_end > next_start {
            if let Some(o) = lines[i].as_object_mut() {
                o.insert("end".into(), json!(next_start));
            }
        }
    }
    Some(json!({"synced": true, "lines": lines}))
}

/// Hesaptaki listeleri çek: (id, isim, kapak).
pub async fn playlists(app: &App) -> Result<Vec<(String, String, String)>, String> {
    let mut out: Vec<(String, String, String)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut r = post(
        app,
        "browse",
        json!({"browseId": "FEmusic_liked_playlists"}),
        "",
        true,
    )
    .await?;
    let mut pages = 0;
    loop {
        for it in all(&r, "musicTwoRowItemRenderer") {
            let bid = first(
                it.get("navigationEndpoint").unwrap_or(&Value::Null),
                "browseEndpoint",
            )
            .and_then(|b| {
                b.get("browseId")
                    .and_then(|x| x.as_str())
                    .map(|s| s.to_string())
            })
            .unwrap_or_default();
            if !bid.starts_with("VL") {
                continue;
            }
            let id = bid.trim_start_matches("VL").to_string();
            if seen.insert(id.clone()) {
                let name = {
                    let n = text(it.get("title"));
                    if n.is_empty() {
                        "liste".into()
                    } else {
                        n
                    }
                };
                out.push((id, name, last_thumb(it.get("thumbnailRenderer"))));
            }
        }
        let token = first(&r, "continuationCommand")
            .and_then(|c| {
                c.get("token")
                    .and_then(|x| x.as_str())
                    .map(|s| s.to_string())
            })
            .filter(|s| !s.is_empty())
            .or_else(|| {
                first(&r, "nextContinuationData")
                    .and_then(|c| {
                        c.get("continuation")
                            .and_then(|x| x.as_str())
                            .map(|s| s.to_string())
                    })
                    .filter(|s| !s.is_empty())
            });
        match token {
            Some(t) if pages < 20 => {
                pages += 1;
                r = post(
                    app,
                    "browse",
                    json!({"continuation": t}),
                    &format!("&ctoken={t}&continuation={t}&type=next"),
                    true,
                )
                .await?;
            }
            _ => break,
        }
    }
    if !out.iter().any(|(id, _, _)| id == "LM") {
        out.push(("LM".into(), "Beğenilen müzikler".into(), String::new()));
    }
    Ok(out)
}

pub async fn sync_one(
    app: &App,
    list_id: &str,
    name: Option<&str>,
    thumb: Option<&str>,
) -> Result<usize, String> {
    let (_, entries) = playlist_rows(
        app,
        list_id,
        5000,
        app.account.logged_in() || list_id == "LM",
        true,
    )
    .await?;
    let n = entries.len();
    let (songs, rows) = entries.into_iter().map(|(song, set_video_id)| {
        let row = PlaylistRow { id: song.id.clone(), set_video_id };
        (song, row)
    }).unzip();
    app.library.upsert_all(songs);
    app.library.sync_rows(&format!("yt:{list_id}"), name, rows, thumb);
    Ok(n)
}

pub async fn sync_all(app: &App) -> Result<Value, String> {
    if !app.account.logged_in() {
        return Err("önce giriş yap".into());
    }
    let lists = playlists(app).await?;
    let mut songs = 0usize;
    let mut synced = 0usize;
    for (i, (id, name, thumb)) in lists.iter().enumerate() {
        *app.account.syncing.lock().unwrap() = format!("{}/{} · {}", i + 1, lists.len(), name);
        match sync_one(
            app,
            id,
            Some(name),
            if thumb.is_empty() { None } else { Some(thumb) },
        )
        .await
        {
            Ok(n) => {
                songs += n;
                synced += 1;
            }
            Err(e) => {
                if id == "LM" {
                    *app.account.syncing.lock().unwrap() = String::new();
                    return Err(e);
                }
                app.log
                    .add("ERR", &format!("YouTube listesi alınamadı ({name}): {e}"));
            }
        }
    }
    *app.account.syncing.lock().unwrap() = String::new();
    app.account_store
        .put("syncedAt", Some(&now_ms().to_string()));
    app.account
        .rev
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    app.log.add(
        "SYS",
        &format!("YouTube eşitlendi: {synced} liste, {songs} şarkı"),
    );
    Ok(json!({"lists": synced, "songs": songs}))
}

// ---- yazma uçları (Kotlin YtAccount.rate + liste düzenleme) ----

/// Beğen / beğeniyi kaldır.
pub async fn rate(app: &App, video_id: &str, on: bool) -> Result<(), String> {
    let endpoint = if on { "like/like" } else { "like/removelike" };
    let body = json!({"target": {"videoId": video_id}});
    post(app, endpoint, body, "", true).await.map(|_| ())
}

/// Yeni liste oluştur, kimliğini döner.
pub async fn create_playlist(
    app: &App,
    name: &str,
    video_ids: Vec<String>,
) -> Result<String, String> {
    let body = json!({"title": name, "videoIds": video_ids, "privacyStatus": "PRIVATE"});
    let r = post(app, "playlist/create", body, "", true).await?;
    let id = r
        .get("playlistId")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    if id.is_empty() {
        Err("YouTube liste kimliği gelmedi".into())
    } else {
        Ok(id)
    }
}

async fn edit_playlist_actions(app: &App, playlist_id: &str, actions: Value) -> Result<(), String> {
    let body = json!({"playlistId": playlist_id, "actions": actions});
    post(app, "browse/edit_playlist", body, "", true)
        .await
        .map(|_| ())
}

pub async fn add_to_playlist(
    app: &App,
    playlist_id: &str,
    video_ids: Vec<String>,
) -> Result<(), String> {
    let actions: Vec<Value> = video_ids
        .into_iter()
        .map(|v| json!({"action": "ADD_VIDEO", "addedVideoId": v}))
        .collect();
    edit_playlist_actions(app, playlist_id, Value::Array(actions)).await
}

fn remove_action(video_id: &str, set_id: Option<&str>) -> Value {
    let mut action = json!({"action": "REMOVE_VIDEO", "removedVideoId": video_id});
    if let Some(id) = set_id {
        action["setVideoId"] = json!(id);
    }
    action
}

pub async fn remove_from_playlist(
    app: &App,
    playlist_id: &str,
    video_id: &str,
    set_id: Option<&str>,
) -> Result<(), String> {
    let actions = Value::Array(vec![remove_action(video_id, set_id)]);
    edit_playlist_actions(app, playlist_id, actions).await
}

pub async fn rename_playlist(app: &App, playlist_id: &str, name: &str) -> Result<(), String> {
    let actions = json!([{"action": "ACTION_SET_PLAYLIST_NAME", "playlistName": name}]);
    edit_playlist_actions(app, playlist_id, actions).await
}

pub async fn delete_playlist(app: &App, playlist_id: &str) -> Result<(), String> {
    post(
        app,
        "playlist/delete",
        json!({"playlistId": playlist_id}),
        "",
        true,
    )
    .await
    .map(|_| ())
}

#[cfg(test)]
mod stream_cache_tests {
    use super::*;

    #[test]
    fn rejection_clears_audio_and_all_heights_for_one_track() {
        cache_put("e02", true, "audio");
        for key in ["e02@720", "e02@1080", "e020@720"] {
            cache_put_video(key, &("video".into(), Some("audio".into())));
        }
        forget_audio("e02");
        assert!(cache_get("e02", true).is_none());
        assert!(video_cache_get("e02@720").is_none());
        assert!(video_cache_get("e02@1080").is_none());
        assert!(video_cache_get("e020@720").is_some());
        forget_audio("e020");
    }

    #[test]
    fn expired_component_invalidates_pair() {
        assert_eq!(stream_ttl("u?otherexpire=1"), Duration::from_secs(1800));
        cache_put_video("expired@720", &("video".into(), Some("u?a=2&expire=1".into())));
        assert!(video_cache_get("expired@720").is_none());
    }
}

#[cfg(test)]
mod playlist_tests {
    use super::*;
    use crate::library::Playlist;

    #[test]
    fn duplicate_rows_survive_sync_reload_and_target_only_the_selected_copy() {
        let first = json!({"playlistItemData":{"videoId":"v","playlistSetVideoId":"one"}});
        let second = json!({"playlistItemData":{"videoId":"v"}, "menu":{"playlistEditEndpoint":{
            "actions":[{"action":"REMOVE_VIDEO","removedVideoId":"v","setVideoId":"two"}]
        }}});
        let mut seen = HashSet::new();
        let mut list = Playlist::from_json(&json!({"id":"p","src":"yt:PL"})).unwrap();
        for item in [&first, &second, &first] {
            if let Some((song, set_video_id)) = playlist_row(item, &mut seen, false) {
                list.rows.push(PlaylistRow { id: song.id, set_video_id });
            }
        }
        let mut list = Playlist::from_json(&list.to_json()).unwrap();
        assert_eq!(list.ids(), ["yt:v", "yt:v"]);
        assert!(list.remove_row(1, "yt:v", "one").is_none());
        let row = list.remove_row(1, "yt:v", "two").unwrap();
        assert_eq!(remove_action("v", row.set_video_id.as_deref()), json!({
            "action":"REMOVE_VIDEO", "removedVideoId":"v", "setVideoId":"two"
        }));
        assert_eq!(list.to_json()["setVideoIds"], json!(["one"]));
        let mut likes = HashSet::new();
        assert!(playlist_row(&first, &mut likes, true).unwrap().1.is_none());
        assert!(playlist_row(&second, &mut likes, true).is_none());
    }

    #[test]
    fn legacy_lists_keep_order_and_avoid_ambiguous_youtube_edits() {
        let item = json!({"playlistItemData":{"videoId":"a"}});
        let mut seen = HashSet::new();
        assert!(playlist_row(&item, &mut seen, false).is_some());
        assert!(playlist_row(&item, &mut seen, false).is_some());
        let old = json!({"id":"p", "src":"yt:PL", "songs":["yt:a","yt:b","yt:a"]});
        let mut p = Playlist::from_json(&old).unwrap();
        assert_eq!(p.to_json()["songs"], old["songs"]);
        assert!(p.remove_row(2, "yt:a", "").is_none());
        let row = p.remove_row(1, "yt:b", "").unwrap();
        assert_eq!(remove_action("b", row.set_video_id.as_deref()),
            json!({"action":"REMOVE_VIDEO","removedVideoId":"b"}));
        p.src = None;
        assert!(p.remove_row(1, "yt:a", "").is_some());
        assert_eq!(p.ids(), ["yt:a"]);
    }
}
