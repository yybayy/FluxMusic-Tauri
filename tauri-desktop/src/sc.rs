// SoundCloud (Kotlin Sc + ScYt). Hesap ve gezinme api-v2.soundcloud.com üzerinden;
// akış adresi (çalma/indirme) yt-dlp ile çözülür (video_for ile YouTube yedeği).
use crate::ctx::App;
use crate::extract;
use crate::library::{Library, Song};
use crate::net;
use crate::thumbs::fix_thumb;
use crate::util::now_ms;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const API: &str = "https://api-v2.soundcloud.com";

pub struct ScState {
    pub token: Mutex<Option<String>>,
    pub rev: AtomicI64,
    pub syncing: Mutex<String>,
    pub urls: Mutex<HashMap<String, String>>,
    pub yt_map: Mutex<HashMap<String, String>>,
    pub client_id: Mutex<Option<String>>,
    pub liked_ids: Mutex<Option<HashSet<i64>>>,
    pub follow_ids: Mutex<Option<HashSet<i64>>>,
}

impl ScState {
    pub fn new() -> Self {
        ScState {
            token: Mutex::new(None),
            rev: AtomicI64::new(0),
            syncing: Mutex::new(String::new()),
            urls: Mutex::new(HashMap::new()),
            yt_map: Mutex::new(HashMap::new()),
            client_id: Mutex::new(None),
            liked_ids: Mutex::new(None),
            follow_ids: Mutex::new(None),
        }
    }
    pub fn load(&self, app: &App) {
        if let Some(j) = app.sc_store.get("urls") {
            if let Ok(v) = serde_json::from_str::<HashMap<String, String>>(&j) {
                *self.urls.lock().unwrap() = v;
            }
        }
        if let Some(j) = app.sc_store.get("ytmap") {
            if let Ok(v) = serde_json::from_str::<HashMap<String, String>>(&j) {
                *self.yt_map.lock().unwrap() = v;
            }
        }
        if let Some(t) = app.sc_store.get("token") {
            *self.token.lock().unwrap() = Some(t);
        }
    }
    pub fn save(&self, app: &App) {
        let urls =
            serde_json::to_string(&*self.urls.lock().unwrap()).unwrap_or_else(|_| "{}".into());
        let map =
            serde_json::to_string(&*self.yt_map.lock().unwrap()).unwrap_or_else(|_| "{}".into());
        app.sc_store.put("urls", Some(&urls));
        app.sc_store.put("ytmap", Some(&map));
    }
    pub fn rev(&self) -> i64 {
        self.rev.load(Ordering::SeqCst)
    }
    pub fn syncing(&self) -> String {
        self.syncing.lock().unwrap().clone()
    }
    pub fn token(&self) -> Option<String> {
        self.token.lock().unwrap().clone()
    }
    pub fn logged_in(&self) -> bool {
        self.token.lock().unwrap().is_some()
    }
    pub fn save_token(&self, app: &App, t: &str) {
        *self.token.lock().unwrap() = Some(t.to_string());
        *self.liked_ids.lock().unwrap() = None;
        *self.follow_ids.lock().unwrap() = None;
        app.sc_store.put("token", Some(t));
    }
    pub fn logout(&self, app: &App) {
        *self.token.lock().unwrap() = None;
        *self.liked_ids.lock().unwrap() = None;
        *self.follow_ids.lock().unwrap() = None;
        app.sc_store.put("token", None);
        self.rev.fetch_add(1, Ordering::SeqCst);
    }
    /// Kotlin Sc.save: profili çekerek doğrula; başarısızsa anahtarı at.
    pub async fn save_verified(&self, app: &App, t: &str) -> Result<(), String> {
        // Telefondan tam çerez metni gelebilir; API yalnızca oauth_token değerini ister.
        let tok = t
            .split(';')
            .map(|s| s.trim())
            .find_map(|p| p.strip_prefix("oauth_token="))
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| t.trim().to_string());
        self.save_token(app, &tok);
        match fetch_info(app).await {
            Ok(()) => {
                self.rev.fetch_add(1, Ordering::SeqCst);
                app.log.add("SYS", "SoundCloud hesabına giriş yapıldı");
                Ok(())
            }
            Err(e) => {
                self.logout(app);
                Err(format!("SoundCloud girişi doğrulanamadı: {e}"))
            }
        }
    }
    pub fn json(&self, app: &App) -> Value {
        let g = |k: &str| app.sc_store.get(k).unwrap_or_default();
        json!({
            "loggedIn": self.logged_in(),
            "name": g("name"),
            "handle": g("handle"),
            "photo": g("photo"),
            "syncedAt": g("syncedAt").parse::<i64>().unwrap_or(0),
        })
    }
}

impl Default for ScState {
    fn default() -> Self {
        Self::new()
    }
}

// ---- yardımcılar ----

fn opt_s(v: &Value, k: &str) -> String {
    match v.get(k) {
        Some(Value::String(s)) if !s.is_empty() && s != "null" => s.clone(),
        _ => String::new(),
    }
}

fn num(v: &Value, k: &str) -> i64 {
    v.get(k).and_then(|x| x.as_i64()).unwrap_or(0)
}

fn boolv(v: &Value, k: &str) -> bool {
    v.get(k).and_then(|x| x.as_bool()).unwrap_or(false)
}

/// Küçük kapak adresini büyüt ("-large" 100px → 500px).
fn big(u: &str) -> String {
    u.replace("-large.", "-t500x500.")
        .replace("-small.", "-t500x500.")
}

/// Kotlin Sc.limited: SNIP → "go+"/"geo", BLOCK → "geo", yoksa null.
fn limited(t: &Value) -> Option<String> {
    match opt_s(t, "policy").as_str() {
        "SNIP" => {
            if opt_s(t, "monetization_model").contains("SUB_HIGH_TIER") {
                Some("go+".into())
            } else {
                Some("geo".into())
            }
        }
        "BLOCK" => Some("geo".into()),
        _ => None,
    }
}

/// Tam parça nesnesi → Song (Kotlin Sc.song). Eksik (sadece kimlikli) nesnelerde None.
fn song_from(t: &Value) -> Option<Song> {
    let id = t.get("id").and_then(|x| x.as_i64()).filter(|i| *i > 0)?;
    let title = opt_s(t, "title");
    if title.is_empty() {
        return None;
    }
    let user = t.get("user");
    let mut art = opt_s(t, "artwork_url");
    if art.is_empty() {
        if let Some(u) = user {
            art = opt_s(u, "avatar_url");
        }
    }
    let artist = t
        .get("publisher_metadata")
        .map(|m| opt_s(m, "artist"))
        .filter(|s| !s.is_empty())
        .or_else(|| user.map(|u| opt_s(u, "username")))
        .unwrap_or_default();
    let dur = t
        .get("full_duration")
        .and_then(|x| x.as_i64())
        .or_else(|| t.get("duration").and_then(|x| x.as_i64()))
        .unwrap_or(0)
        / 1000;
    Some(Song {
        id: format!("sc:{id}"),
        title,
        artist,
        album: String::new(),
        duration_sec: dur,
        thumb: big(&art),
        file: None,
        added_at: now_ms(),
        liked: false,
        played_at: 0,
        plays: 0,
            video: false,
    })
}

/// Parça satırı (arama, akış): şarkı + sayılar, dalga formu, kısıt.
fn track_json(t: &Value) -> Option<Value> {
    let s = song_from(t)?;
    let mut o = s.ui_json();
    if let Some(m) = o.as_object_mut() {
        m.insert("kind".into(), json!("song"));
        m.insert("plays".into(), json!(num(t, "playback_count")));
        m.insert("likes".into(), json!(num(t, "likes_count")));
        m.insert("reposts".into(), json!(num(t, "reposts_count")));
        m.insert("comments".into(), json!(num(t, "comment_count")));
        m.insert("genre".into(), json!(opt_s(t, "genre")));
        m.insert("created".into(), json!(opt_s(t, "created_at")));
        m.insert("waveform".into(), json!(opt_s(t, "waveform_url")));
        m.insert("user".into(), json!(opt_s(user_of(t), "username")));
        m.insert("userId".into(), json!(num(user_of(t), "id")));
        m.insert(
            "limited".into(),
            limited(t).map(|x| json!(x)).unwrap_or(Value::Null),
        );
    }
    Some(o)
}

fn user_of(t: &Value) -> &Value {
    t.get("user").unwrap_or(&Value::Null)
}

fn user_json(u: &Value) -> Value {
    json!({
        "kind": "artist",
        "artist": format!("sc:{}", num(u, "id")),
        "title": opt_s(u, "username"),
        "subs": num(u, "followers_count"),
        "thumb": big(&opt_s(u, "avatar_url")),
        "city": opt_s(u, "city"),
        "tracks": num(u, "track_count"),
        "verified": boolv(u, "verified"),
    })
}

fn list_json(p: &Value) -> Value {
    let art = {
        let a = opt_s(p, "artwork_url");
        if !a.is_empty() {
            a
        } else {
            p.get("user")
                .map(|u| opt_s(u, "avatar_url"))
                .unwrap_or_default()
        }
    };
    let id = p
        .get("id")
        .map(|x| x.to_string().trim_matches('"').to_string())
        .unwrap_or_default();
    json!({
        "kind": "list",
        "url": format!("sc:{id}"),
        "list": format!("sc:{id}"),
        "title": opt_s(p, "title"),
        "artist": p.get("user").map(|u| opt_s(u, "username")).unwrap_or_default(),
        "count": num(p, "track_count"),
        "thumb": big(&art),
        "album": boolv(p, "is_album"),
        "likes": num(p, "likes_count"),
    })
}

// ---- API erişimi ----

/// SoundCloud web istemcisinin client_id'sini çıkar (Kotlin NewPipe helper yerine).
async fn resolve_client_id() -> Result<String, String> {
    let html = net::client()
        .get("https://soundcloud.com/")
        .header("User-Agent", net::UA)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .text()
        .await
        .map_err(|e| e.to_string())?;
    let re = regex_lite::Regex::new(r#"https://a-v2\.sndcdn\.com/assets/[^"]+\.js"#).unwrap();
    let script = re.find_iter(&html).last().map(|m| m.as_str().to_string());
    let script = script.ok_or("SoundCloud betiği bulunamadı")?;
    let js = net::client()
        .get(&script)
        .header("User-Agent", net::UA)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .text()
        .await
        .map_err(|e| e.to_string())?;
    for pat in [
        r#"client_id:"([a-zA-Z0-9]{32})""#,
        r#"client_id=([a-zA-Z0-9]{32})"#,
    ] {
        if let Ok(re) = regex_lite::Regex::new(pat) {
            if let Some(c) = re.captures(&js) {
                if let Some(m) = c.get(1) {
                    return Ok(m.as_str().to_string());
                }
            }
        }
    }
    Err("SoundCloud client_id bulunamadı".into())
}

pub async fn client_id(app: &App) -> Result<String, String> {
    if let Some(c) = app.sc.client_id.lock().unwrap().clone() {
        return Ok(c);
    }
    // Kalıcı kayıt varsa anasayfa + büyük JS betiği indirilmez (ilk SC tıklamasında ~1 sn kazanç).
    if let Some(c) = app.sc_store.get("client_id").filter(|s| s.len() == 32) {
        *app.sc.client_id.lock().unwrap() = Some(c.clone());
        return Ok(c);
    }
    let c = resolve_client_id().await?;
    *app.sc.client_id.lock().unwrap() = Some(c.clone());
    app.sc_store.put("client_id", Some(&c));
    Ok(c)
}

/// api-v2 isteği; yazma işlemleri (beğen, yorum) giriş ister.
async fn req(
    app: &App,
    method: &str,
    path_or_url: &str,
    body: Option<&Value>,
) -> Result<Value, String> {
    let base = if path_or_url.starts_with("http") {
        path_or_url.to_string()
    } else {
        format!("{API}{path_or_url}")
    };
    let cid = client_id(app).await?;
    let sep = if base.contains('?') { '&' } else { '?' };
    let url = format!("{base}{sep}client_id={cid}");
    let m = reqwest::Method::from_bytes(method.as_bytes()).map_err(|e| e.to_string())?;
    let token = app.sc.token();
    let mut r = net::client()
        .request(m, &url)
        .header("User-Agent", net::UA)
        .header("Origin", "https://soundcloud.com")
        .header("Referer", "https://soundcloud.com/");
    if let Some(t) = &token {
        r = r.header("Authorization", format!("OAuth {t}"));
    } else if method != "GET" {
        return Err("önce SoundCloud'a giriş yap".into());
    }
    if let Some(b) = body {
        r = r
            .header("Content-Type", "application/json; charset=utf-8")
            .body(b.to_string());
    } else if method != "GET" && method != "DELETE" {
        r = r.body(String::new());
    }
    let resp = r.send().await.map_err(|e| e.to_string())?;
    let code = resp.status().as_u16();
    if code == 401 && token.is_some() {
        return Err("SoundCloud oturumu sona ermiş: tekrar giriş yap".into());
    }
    if !(200..300).contains(&code) {
        return Err(format!("SoundCloud HTTP {code}"));
    }
    let text = resp.text().await.unwrap_or_default();
    let text = text.trim().to_string();
    if text.is_empty() {
        return Ok(json!({}));
    }
    if text.starts_with('[') {
        let arr: Value = serde_json::from_str(&text).unwrap_or(json!([]));
        return Ok(json!({ "collection": arr }));
    }
    serde_json::from_str::<Value>(&text).map_err(|e| e.to_string())
}

async fn get(app: &App, path: &str) -> Result<Value, String> {
    req(app, "GET", path, None).await
}

/// next_href'leri izleyerek koleksiyonu topla.
async fn collect(app: &App, first: &str, limit: usize) -> Vec<Value> {
    let mut out = Vec::new();
    let mut url = Some(first.to_string());
    while let Some(u) = url {
        if out.len() >= limit {
            break;
        }
        let r = match get(app, &u).await {
            Ok(r) => r,
            Err(_) => break,
        };
        let arr = r
            .get("collection")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        for it in arr {
            out.push(it);
            if out.len() >= limit {
                break;
            }
        }
        url = r
            .get("next_href")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty() && *s != "null")
            .map(|s| s.to_string());
    }
    out
}

/// Tek sayfa: parça / liste / repost öğelerini toplar, sonraki sayfanın adresini döner.
async fn page(app: &App, url: &str) -> (Vec<Value>, Option<String>) {
    let r = match get(app, url).await {
        Ok(r) => r,
        Err(_) => return (Vec::new(), None),
    };
    let arr = r
        .get("collection")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::new();
    for o in arr {
        let kind = opt_s(&o, "kind");
        if kind == "track" {
            if let Some(j) = track_json(&o) {
                out.push(j);
            }
        } else if kind == "playlist" {
            out.push(list_json(&o));
        } else if let Some(t) = o.get("track").filter(|x| !x.is_null()) {
            if let Some(j) = track_json(t) {
                out.push(j);
            }
        } else if let Some(p) = o.get("playlist").filter(|x| !x.is_null()) {
            out.push(list_json(p));
        }
    }
    let next = r
        .get("next_href")
        .and_then(|x| x.as_str())
        .filter(|s| s.starts_with(API))
        .map(|s| s.to_string());
    (out, next)
}

/// Liste içindeki eksik parçaları (sadece id) toplu doldur, sırayı koru (Kotlin Sc.fill).
async fn fill(app: &App, tracks: &[Value]) -> Vec<Song> {
    let mut full: HashMap<i64, Song> = HashMap::new();
    let mut order: Vec<i64> = Vec::new();
    let mut missing: Vec<i64> = Vec::new();
    for t in tracks {
        let id = num(t, "id");
        if id <= 0 {
            continue;
        }
        order.push(id);
        match song_from(t) {
            Some(s) => {
                full.insert(id, s);
            }
            None => missing.push(id),
        }
    }
    for chunk in missing.chunks(50) {
        let ids = chunk
            .iter()
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(",");
        if let Ok(r) = get(app, &format!("/tracks?ids={ids}")).await {
            if let Some(a) = r.get("collection").and_then(|x| x.as_array()) {
                for t in a {
                    if let Some(s) = song_from(t) {
                        let id = num(t, "id");
                        full.insert(id, s);
                    }
                }
            }
        }
    }
    order.iter().filter_map(|i| full.get(i).cloned()).collect()
}

// ---- hesap ----

async fn fetch_info(app: &App) -> Result<(), String> {
    let me = get(app, "/me").await?;
    app.sc_store.put("id", Some(&num(&me, "id").to_string()));
    let name = {
        let n = opt_s(&me, "full_name");
        if n.is_empty() {
            opt_s(&me, "username")
        } else {
            n
        }
    };
    app.sc_store.put("name", Some(&name));
    let permalink = opt_s(&me, "permalink");
    let handle = if permalink.is_empty() {
        String::new()
    } else {
        format!("@{permalink}")
    };
    app.sc_store.put("handle", Some(&handle));
    app.sc_store
        .put("photo", Some(&big(&opt_s(&me, "avatar_url"))));
    app.sc.rev.fetch_add(1, Ordering::SeqCst);
    Ok(())
}

async fn my_id(app: &App) -> Result<String, String> {
    if let Some(id) = app.sc_store.get("id") {
        if id != "0" && !id.is_empty() {
            return Ok(id);
        }
    }
    fetch_info(app).await?;
    app.sc_store.get("id").ok_or_else(|| "profil yok".into())
}

async fn liked(app: &App, id: &str) -> bool {
    if !app.sc.logged_in() {
        return false;
    }
    let need = app.sc.liked_ids.lock().unwrap().is_none();
    if need {
        let mut set = HashSet::new();
        if let Ok(me) = my_id(app).await {
            if let Ok(r) = get(app, &format!("/users/{me}/track_likes/ids?limit=5000")).await {
                if let Some(a) = r.get("collection").and_then(|x| x.as_array()) {
                    for v in a {
                        if let Some(n) = v.as_i64() {
                            set.insert(n);
                        }
                    }
                }
            }
        }
        *app.sc.liked_ids.lock().unwrap() = Some(set);
    }
    let hit = id.parse::<i64>().ok();
    app.sc
        .liked_ids
        .lock()
        .unwrap()
        .as_ref()
        .map(|s| hit.map(|n| s.contains(&n)).unwrap_or(false))
        .unwrap_or(false)
}

async fn is_following(app: &App, id: &str) -> bool {
    if !app.sc.logged_in() {
        return false;
    }
    let need = app.sc.follow_ids.lock().unwrap().is_none();
    if need {
        let mut set = HashSet::new();
        if let Ok(me) = my_id(app).await {
            if let Ok(r) = get(app, &format!("/users/{me}/followings/ids?limit=5000")).await {
                if let Some(a) = r.get("collection").and_then(|x| x.as_array()) {
                    for v in a {
                        if let Some(n) = v.as_i64() {
                            if n > 0 {
                                set.insert(n);
                            }
                        }
                    }
                }
            }
        }
        *app.sc.follow_ids.lock().unwrap() = Some(set);
    }
    let hit = id.parse::<i64>().ok();
    app.sc
        .follow_ids
        .lock()
        .unwrap()
        .as_ref()
        .map(|s| hit.map(|n| s.contains(&n)).unwrap_or(false))
        .unwrap_or(false)
}

// ---- kitaplık / eşitleme ----

async fn likes(app: &App) -> Result<Vec<Song>, String> {
    let me = my_id(app).await?;
    let items = collect(
        app,
        &format!("/users/{me}/track_likes?limit=200&linked_partitioning=1"),
        5000,
    )
    .await;
    let mut map: HashMap<String, Song> = HashMap::new();
    for o in items {
        if let Some(t) = o.get("track") {
            if let Some(s) = song_from(t) {
                map.insert(s.id.clone(), s);
            }
        }
    }
    Ok(map.into_values().collect())
}

async fn playlists(app: &App) -> Result<Vec<(String, String, String)>, String> {
    let items = collect(app, "/me/library/all?limit=50&linked_partitioning=1", 5000).await;
    let mut map: HashMap<String, (String, String, String)> = HashMap::new();
    for o in items {
        let p = o.get("playlist").or_else(|| o.get("system_playlist"));
        let p = match p {
            Some(p) if !p.is_null() => p,
            _ => continue,
        };
        if opt_s(p, "kind") == "system-playlist" {
            continue;
        }
        let id = p
            .get("id")
            .map(|x| x.to_string().trim_matches('"').to_string())
            .filter(|s| !s.is_empty());
        let id = match id {
            Some(i) => i,
            None => continue,
        };
        let art = opt_s(p, "artwork_url");
        let name = {
            let t = opt_s(p, "title");
            if t.is_empty() {
                "liste".to_string()
            } else {
                t
            }
        };
        map.insert(id.clone(), (id, name, big(&art)));
    }
    Ok(map.into_values().collect())
}

async fn playlist_songs(app: &App, id: &str) -> Result<(Option<String>, Vec<Song>), String> {
    let p = get(app, &format!("/playlists/{id}?representation=full")).await?;
    let title = opt_s(&p, "title");
    let tracks = p
        .get("tracks")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let songs = fill(app, &tracks).await;
    Ok((if title.is_empty() { None } else { Some(title) }, songs))
}

async fn sync_one_impl(
    app: &App,
    list_id: &str,
    name: Option<&str>,
    thumb: Option<&str>,
) -> Result<usize, String> {
    if list_id == "likes" {
        let liked = likes(app).await?;
        app.library.upsert_all(liked.clone());
        app.library.sync_playlist(
            "sc:likes",
            Some("SoundCloud beğenilenler"),
            liked.iter().map(|s| s.id.clone()).collect(),
            None,
        );
        return Ok(liked.len());
    }
    let (title, songs) = playlist_songs(app, list_id).await?;
    app.library.upsert_all(songs.clone());
    let n = songs.len();
    app.library.sync_playlist(
        &format!("sc:{list_id}"),
        Some(
            name.filter(|s| !s.is_empty())
                .or(title.as_deref())
                .unwrap_or("liste"),
        ),
        songs.iter().map(|s| s.id.clone()).collect(),
        thumb,
    );
    Ok(n)
}

/// Kotlin Sc.syncAll: beğenilenler + kitaplıktaki listeler.
pub async fn sync_all(app: &App) -> Result<Value, String> {
    if !app.sc.logged_in() {
        return Err("önce SoundCloud'a giriş yap".into());
    }
    let mut songs = 0usize;
    let mut lists = 0usize;
    *app.sc.syncing.lock().unwrap() = "beğenilenler".into();
    let liked = match likes(app).await {
        Ok(l) => l,
        Err(e) => {
            *app.sc.syncing.lock().unwrap() = String::new();
            return Err(e);
        }
    };
    app.library.upsert_all(liked.clone());
    app.library.sync_playlist(
        "sc:likes",
        Some("SoundCloud beğenilenler"),
        liked.iter().map(|s| s.id.clone()).collect(),
        None,
    );
    songs += liked.len();
    lists += 1;
    if let Ok(pls) = playlists(app).await {
        let total = pls.len();
        for (i, (id, name, thumb)) in pls.into_iter().enumerate() {
            *app.sc.syncing.lock().unwrap() = format!("{}/{} · {}", i + 1, total, name);
            match sync_one_impl(app, &id, Some(&name), Some(&thumb)).await {
                Ok(n) => songs += n,
                Err(e) => app.log.add(
                    "ERR",
                    &format!("SoundCloud listesi alınamadı ({name}): {e}"),
                ),
            }
            lists += 1;
        }
    }
    *app.sc.syncing.lock().unwrap() = String::new();
    app.sc_store.put("syncedAt", Some(&now_ms().to_string()));
    app.sc.rev.fetch_add(1, Ordering::SeqCst);
    app.log.add(
        "SYS",
        &format!("SoundCloud eşitlendi: {lists} liste, {songs} şarkı"),
    );
    Ok(json!({"lists": lists, "songs": songs}))
}

/// syncList (köprü): tek listeyi yeniden çek.
pub async fn sync_one(app: &App, src: &str, name: Option<&str>) -> Result<usize, String> {
    sync_one_impl(app, src, name, None).await
}

// ---- arama / ana sayfa ----

fn enc(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
}

async fn collect_users(app: &App, first: &str, limit: usize) -> Vec<Value> {
    collect(app, first, limit)
        .await
        .into_iter()
        .map(|u| user_json(&u))
        .collect()
}

/// SoundCloud araması (filter: songs | playlists | albums | artists). Biçim YouTube aramasıyla aynı.
pub async fn search_json(app: &App, q: &str, filter: &str) -> Result<Value, String> {
    let q = enc(q);
    let mut out: Vec<Value> = Vec::new();
    match filter {
        "playlists" | "albums" => {
            let ep = if filter == "albums" {
                "albums"
            } else {
                "playlists_without_albums"
            };
            let r = get(app, &format!("/search/{ep}?q={q}&limit=30")).await?;
            if let Some(a) = r.get("collection").and_then(|x| x.as_array()) {
                for p in a {
                    out.push(list_json(p));
                }
            }
        }
        "artists" => {
            let r = get(app, &format!("/search/users?q={q}&limit=30")).await?;
            if let Some(a) = r.get("collection").and_then(|x| x.as_array()) {
                for u in a {
                    out.push(user_json(u));
                }
            }
        }
        _ => {
            let r = get(app, &format!("/search/tracks?q={q}&limit=30")).await?;
            if let Some(a) = r.get("collection").and_then(|x| x.as_array()) {
                for t in a {
                    if let Some(j) = track_json(t) {
                        out.push(j);
                    }
                }
            }
        }
    }
    Ok(Value::Array(out))
}

/// "Her şey" araması: {users:[…], items:[parça | liste], total}.
pub async fn search_all(app: &App, q: &str) -> Result<Value, String> {
    let r = get(app, &format!("/search?q={}&limit=40", enc(q))).await?;
    let mut users: Vec<Value> = Vec::new();
    let mut items: Vec<Value> = Vec::new();
    if let Some(a) = r.get("collection").and_then(|x| x.as_array()) {
        for o in a {
            match opt_s(o, "kind").as_str() {
                "user" => users.push(user_json(o)),
                "track" => {
                    if let Some(j) = track_json(o) {
                        items.push(j);
                    }
                }
                "playlist" => items.push(list_json(o)),
                _ => {}
            }
        }
    }
    Ok(json!({"users": users, "items": items, "total": num(&r, "total_results")}))
}

/// SoundCloud modunun ana sayfası (YT ana sayfasıyla aynı biçim).
pub async fn home(app: &App) -> Result<Value, String> {
    let mut out: Vec<Value> = Vec::new();
    let sec = |title: &str, strap: &str, items: Vec<Value>, out: &mut Vec<Value>| {
        if !items.is_empty() {
            out.push(json!({"title": title, "strap": strap, "rows": false, "items": items}));
        }
    };
    if app.sc.logged_in() {
        if let Ok(f) = feed(app, 30).await {
            let items = f.as_array().cloned().unwrap_or_default();
            sec("Akışından", "takip ettiklerin", items, &mut out);
        }
        if let Ok(me) = my_id(app).await {
            let raw = collect(
                app,
                &format!("/users/{me}/track_likes?limit=24&linked_partitioning=1"),
                24,
            )
            .await;
            let mut items = Vec::new();
            for o in raw {
                if let Some(t) = o.get("track") {
                    if let Some(s) = song_from(t) {
                        let mut j = s.ui_json();
                        if let Some(m) = j.as_object_mut() {
                            m.insert("kind".into(), json!("song"));
                        }
                        items.push(j);
                    }
                }
            }
            let name = app.sc_store.get("name").unwrap_or_default();
            sec("Beğendiklerin", &name, items, &mut out);
        }
        if let Ok(pls) = playlists(app).await {
            let items: Vec<Value> = pls
                .into_iter()
                .take(24)
                .map(|(id, name, thumb)| {
                    json!({"kind": "list", "list": format!("sc:{id}"), "title": name, "artist": "liste", "thumb": thumb})
                })
                .collect();
            sec("Listelerin", "kitaplık", items, &mut out);
        }
    }
    if let Ok(r) = get(app, "/mixed-selections?limit=10").await {
        if let Some(a) = r.get("collection").and_then(|x| x.as_array()) {
            for m in a {
                let mut items = Vec::new();
                let c = m
                    .get("items")
                    .and_then(|x| x.get("collection"))
                    .and_then(|x| x.as_array());
                if let Some(c) = c {
                    for p in c {
                        if opt_s(p, "kind") == "system-playlist" {
                            continue;
                        }
                        let pid = p
                            .get("id")
                            .map(|x| x.to_string().trim_matches('"').to_string())
                            .unwrap_or_default();
                        if pid.is_empty() {
                            continue;
                        }
                        items.push(json!({
                            "kind": "list",
                            "list": format!("sc:{pid}"),
                            "title": opt_s(p, "title"),
                            "artist": p.get("user").map(|u| opt_s(u, "username")).unwrap_or_default(),
                            "thumb": big(&opt_s(p, "artwork_url")),
                        }));
                    }
                }
                let title = {
                    let t = opt_s(m, "title");
                    if t.is_empty() {
                        "Keşfet".to_string()
                    } else {
                        t
                    }
                };
                sec(&title, "SoundCloud", items, &mut out);
            }
        }
    }
    Ok(Value::Array(out))
}

// ---- liste / akış ----

/// Liste aç: {name, songs}.
pub async fn open_list(app: &App, id: &str) -> Result<Value, String> {
    let (name, songs) = playlist_songs(app, id).await?;
    let arr: Vec<Value> = songs.iter().map(|s| s.ui_json()).collect();
    Ok(json!({"name": name.unwrap_or_else(|| "liste".into()), "songs": arr}))
}

/// Albüm / liste kartı (SoundCloud profilindeki gibi): liste bilgisi + tüm parçalar (dalga formlu).
pub async fn list_card(app: &App, id: &str) -> Result<Value, String> {
    let p = get(app, &format!("/playlists/{id}?representation=full")).await?;
    let arr = p
        .get("tracks")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let mut full: HashMap<i64, Value> = HashMap::new();
    let mut order: Vec<i64> = Vec::new();
    for t in &arr {
        let tid = num(t, "id");
        if tid <= 0 {
            continue;
        }
        order.push(tid);
        if t.get("title").is_some() {
            full.insert(tid, t.clone());
        }
    }
    let missing: Vec<i64> = order
        .iter()
        .cloned()
        .filter(|i| !full.contains_key(i))
        .collect();
    for chunk in missing.chunks(50) {
        let ids = chunk
            .iter()
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(",");
        if let Ok(r) = get(app, &format!("/tracks?ids={ids}")).await {
            if let Some(a) = r.get("collection").and_then(|x| x.as_array()) {
                for t in a {
                    full.insert(num(t, "id"), t.clone());
                }
            }
        }
    }
    let mut tracks: Vec<Value> = Vec::new();
    for tid in &order {
        if let Some(t) = full.get(tid) {
            if let Some(j) = track_json(t) {
                tracks.push(j);
            }
        }
    }
    let date = {
        let d = opt_s(&p, "release_date");
        if d.is_empty() {
            opt_s(&p, "created_at")
        } else {
            d
        }
    };
    let year: String = date.chars().take(4).collect();
    let mut o = list_json(&p);
    if let Some(m) = o.as_object_mut() {
        m.insert("tracks".into(), Value::Array(tracks));
        m.insert("year".into(), json!(year));
        m.insert("created".into(), json!(date));
        m.insert("genre".into(), json!(opt_s(&p, "genre")));
        m.insert("reposts".into(), json!(num(&p, "reposts_count")));
    }
    Ok(o)
}

/// Sanatçı sayfasında kaydırdıkça devamı: {items, next}. Sadece api-v2 adresleri.
pub async fn more(app: &App, url: &str) -> Result<Value, String> {
    if !url.starts_with(API) {
        return Err("geçersiz adres".into());
    }
    let (items, next) = page(app, url).await;
    Ok(json!({"items": items, "next": next.map(|s| json!(s)).unwrap_or(Value::Null)}))
}

/// Akış: takip ettiklerinin paylaşımları ve repostları. [{song…, by, repost}]
pub async fn feed(app: &App, limit: usize) -> Result<Value, String> {
    let mut out: Vec<Value> = Vec::new();
    if !app.sc.logged_in() {
        return Ok(Value::Array(out));
    }
    let r = get(app, &format!("/stream?limit={limit}")).await?;
    if let Some(a) = r.get("collection").and_then(|x| x.as_array()) {
        for it in a {
            let t = match it.get("track").filter(|x| !x.is_null()) {
                Some(t) => t,
                None => continue,
            };
            if let Some(mut j) = track_json(t) {
                if let Some(m) = j.as_object_mut() {
                    m.insert(
                        "by".into(),
                        json!(it
                            .get("user")
                            .map(|u| opt_s(u, "username"))
                            .unwrap_or_default()),
                    );
                    m.insert("repost".into(), json!(opt_s(it, "type").contains("repost")));
                }
                out.push(j);
            }
        }
    }
    Ok(Value::Array(out))
}

/// SoundCloud kitaplığı: son çalınanlar, beğeniler, listeler, albümler, takip edilenler, geçmiş.
pub async fn library(app: &App) -> Result<Value, String> {
    if !app.sc.logged_in() {
        return Err("önce SoundCloud'a giriş yap".into());
    }
    let me = my_id(app).await?;
    let mut recent: Vec<Value> = Vec::new();
    for o in collect(
        app,
        "/me/play-history/contexts?limit=12&linked_partitioning=1",
        12,
    )
    .await
    {
        if let Some(p) = o.get("playlist").filter(|x| !x.is_null()) {
            recent.push(list_json(p));
        } else if let Some(u) = o.get("user").filter(|x| !x.is_null()) {
            recent.push(user_json(u));
        } else if let Some(t) = o.get("track").filter(|x| !x.is_null()) {
            if let Some(j) = track_json(t) {
                recent.push(j);
            }
        }
    }
    let mut likes_arr: Vec<Value> = Vec::new();
    for o in collect(
        app,
        &format!("/users/{me}/track_likes?limit=48&linked_partitioning=1"),
        48,
    )
    .await
    {
        if let Some(t) = o.get("track") {
            if let Some(j) = track_json(t) {
                likes_arr.push(j);
            }
        }
    }
    let mut playlists_arr: Vec<Value> = Vec::new();
    let mut albums: Vec<Value> = Vec::new();
    for o in collect(app, "/me/library/all?limit=50&linked_partitioning=1", 200).await {
        let p = match o.get("playlist").filter(|x| !x.is_null()) {
            Some(p) => p,
            None => continue,
        };
        let j = list_json(p);
        let is_album = opt_s(&o, "type").starts_with("album") || boolv(p, "is_album");
        if is_album {
            albums.push(j);
        } else {
            playlists_arr.push(j);
        }
    }
    let following = collect_users(
        app,
        &format!("/users/{me}/followings?limit=48&linked_partitioning=1"),
        48,
    )
    .await;
    let mut history: Vec<Value> = Vec::new();
    for o in collect(
        app,
        &format!("/me/play-history/tracks?limit=48&linked_partitioning=1"),
        48,
    )
    .await
    {
        if let Some(t) = o.get("track") {
            if let Some(j) = track_json(t) {
                history.push(j);
            }
        }
    }
    Ok(json!({
        "recent": recent, "likes": likes_arr, "playlists": playlists_arr,
        "albums": albums, "following": following, "history": history,
    }))
}

// ---- parça sayfası ----

/// Parça sayfası: başlık, sanatçı kartı, sayılar, dalga formu adresi.
/// soundcloud.com bağlantısını parçaya çöz. /resolve sayacı olmadan da çalışır
/// (client_id gerekir). Parça değilse (liste/kullanıcı) hata döner.
pub async fn resolve_track(app: &App, url: &str) -> Result<Value, String> {
    if !url.contains("soundcloud.com") {
        return Err("geçerli bir SoundCloud bağlantısı değil".into());
    }
    let v = req(app, "GET", &format!("{API}/resolve?url={url}"), None).await?;
    let kind = v.get("kind").and_then(|x| x.as_str()).unwrap_or("");
    match kind {
        "track" => track(app, &v.get("id").and_then(|x| x.as_i64()).unwrap_or(0).to_string()).await,
        "playlist" => {
            // Liste: ilk parçayı oynatmak için liste açılışı kullanılır.
            let id = v.get("id").and_then(|x| x.as_i64()).unwrap_or(0);
            open_list(app, &id.to_string()).await
        }
        _ => Err("bu bağlantı bir parça ya da liste değil".into()),
    }
}

pub async fn track(app: &App, id: &str) -> Result<Value, String> {
    let t = get(app, &format!("/tracks/{id}")).await?;
    let u = user_of(&t);
    let s = song_from(&t);
    let is_liked = liked(app, id).await;
    let me_name = app.sc_store.get("name").unwrap_or_default();
    let me_photo = app.sc_store.get("photo").unwrap_or_default();
    Ok(json!({
        "id": format!("sc:{id}"),
        "title": opt_s(&t, "title"),
        "artist": s.as_ref().map(|x| x.artist.clone()).unwrap_or_default(),
        "thumb": s.as_ref().map(|x| x.thumb.clone()).unwrap_or_default(),
        "genre": opt_s(&t, "genre"),
        "created": opt_s(&t, "created_at"),
        "dur": t.get("full_duration").and_then(|x| x.as_i64()).or_else(|| t.get("duration").and_then(|x| x.as_i64())).unwrap_or(0),
        "plays": num(&t, "playback_count"),
        "likes": num(&t, "likes_count"),
        "reposts": num(&t, "reposts_count"),
        "comments": num(&t, "comment_count"),
        "commentable": t.get("commentable").and_then(|x| x.as_bool()).unwrap_or(true),
        "url": opt_s(&t, "permalink_url"),
        "desc": opt_s(&t, "description"),
        "liked": is_liked,
        "loggedIn": app.sc.logged_in(),
        "me": {"name": me_name, "photo": me_photo},
        "waveform": opt_s(&t, "waveform_url"),
        "limited": limited(&t).map(|x| json!(x)).unwrap_or(Value::Null),
        "user": {
            "id": num(u, "id"),
            "name": opt_s(u, "username"),
            "avatar": big(&opt_s(u, "avatar_url")),
            "followers": num(u, "followers_count"),
            "tracks": num(u, "track_count"),
            "city": opt_s(u, "city"),
            "url": opt_s(u, "permalink_url"),
        },
    }))
}

/// Sanatçı sayfası: eski alanlar + masaüstü SoundCloud sayfası için "sc" alt-nesnesi.
pub async fn artist(app: &App, id: &str) -> Result<Value, String> {
    let u = get(app, &format!("/users/{id}")).await?;
    let (popular, n_pop) = page(
        app,
        &format!("/users/{id}/toptracks?limit=20&linked_partitioning=1"),
    )
    .await;
    let (_recent, n_rec) = page(
        app,
        &format!("/users/{id}/tracks?limit=20&linked_partitioning=1"),
    )
    .await;
    let (_reposts, n_rep) = page(
        app,
        &format!("/stream/users/{id}/reposts?limit=20&linked_partitioning=1"),
    )
    .await;
    let (albums, n_alb) = page(
        app,
        &format!("/users/{id}/albums?limit=20&linked_partitioning=1"),
    )
    .await;
    let (pls, n_pl) = page(
        app,
        &format!("/users/{id}/playlists_without_albums?limit=20&linked_partitioning=1"),
    )
    .await;
    let related = collect_users(
        app,
        &format!("/users/{id}/relatedartists?limit=12&linked_partitioning=1"),
        12,
    )
    .await;
    let fans = collect_users(
        app,
        &format!("/users/{id}/followers?limit=12&linked_partitioning=1"),
        12,
    )
    .await;
    let following = is_following(app, id).await;

    let mut next = Map::new();
    let put_next = |k: &str, v: Option<String>, next: &mut Map<String, Value>| {
        if let Some(v) = v {
            next.insert(k.to_string(), json!(v));
        }
    };
    put_next("popular", n_pop, &mut next);
    put_next("recent", n_rec, &mut next);
    put_next("reposts", n_rep, &mut next);
    put_next("albums", n_alb, &mut next);
    put_next("playlists", n_pl, &mut next);

    let badges = u.get("badges");
    let banner = u
        .get("visuals")
        .and_then(|v| v.get("visuals"))
        .and_then(|x| x.as_array())
        .and_then(|a| a.first())
        .map(|it| opt_s(it, "visual_url"))
        .unwrap_or_default();
    let verified = boolv(&u, "verified") || badges.map(|b| boolv(b, "verified")).unwrap_or(false);
    let pro = badges
        .map(|b| boolv(b, "pro") || boolv(b, "pro_unlimited") || boolv(b, "creator_mid_tier"))
        .unwrap_or(false);

    let sc = json!({
        "id": format!("sc:{id}"),
        "name": opt_s(&u, "username"),
        "full": opt_s(&u, "full_name"),
        "avatar": big(&opt_s(&u, "avatar_url")),
        "banner": banner,
        "city": opt_s(&u, "city"),
        "country": opt_s(&u, "country_code"),
        "verified": verified,
        "pro": pro,
        "followers": num(&u, "followers_count"),
        "followings": num(&u, "followings_count"),
        "tracks": num(&u, "track_count"),
        "desc": opt_s(&u, "description"),
        "url": opt_s(&u, "permalink_url"),
        "popular": popular,
        "recent": [],
        "reposts": [],
        "albums": albums,
        "playlists": pls,
        "next": Value::Object(next),
        "related": related,
        "fans": fans,
        "following": following,
    });

    let songs = sc.get("popular").cloned().unwrap_or(json!([]));
    let old: Vec<Value> = pls
        .iter()
        .map(|p| {
            json!({
                "kind": "list",
                "list": opt_s(p, "url"),
                "title": opt_s(p, "title"),
                "artist": format!("{} parça", num(p, "count")),
                "thumb": opt_s(p, "thumb"),
            })
        })
        .collect();

    Ok(json!({
        "name": opt_s(&u, "username"),
        "thumb": big(&opt_s(&u, "avatar_url")),
        "songs": songs,
        "songsTitle": "Popüler parçalar",
        "listsTitle": "Listeler",
        "lists": old,
        "all": Value::Null,
        "sc": sc,
    }))
}

// ---- beğeni / yorum / takip / dalga formu ----

/// Zamanlı yorumlar (en yeniler önce).
pub async fn comments(app: &App, id: &str) -> Result<Value, String> {
    let mut out: Vec<Value> = Vec::new();
    let mut url = Some(format!(
        "/tracks/{id}/comments?threaded=0&filter_replies=0&limit=200&linked_partitioning=1"
    ));
    let mut pages = 0;
    while let Some(u) = url {
        if pages >= 3 {
            break;
        }
        pages += 1;
        let r = match get(app, &u).await {
            Ok(r) => r,
            Err(_) => break,
        };
        let a = match r.get("collection").and_then(|x| x.as_array()) {
            Some(a) => a,
            None => break,
        };
        for c in a {
            let uu = c.get("user");
            out.push(json!({
                "id": num(c, "id"),
                "body": opt_s(c, "body"),
                "at": c.get("timestamp").and_then(|x| x.as_i64()).unwrap_or(-1),
                "created": opt_s(c, "created_at"),
                "user": uu.map(|x| opt_s(x, "username")).unwrap_or_default(),
                "avatar": uu.map(|x| opt_s(x, "avatar_url")).unwrap_or_default(),
            }));
        }
        url = r
            .get("next_href")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty() && *s != "null")
            .map(|s| s.to_string());
    }
    Ok(Value::Array(out))
}

/// Dalga formu: 0..1 arası [n] çubuk.
pub async fn waveform(app: &App, url: &str, n: usize) -> Result<Value, String> {
    let _ = app;
    if !url.starts_with("https://wave.sndcdn.com/") && !url.starts_with("https://wv.sndcdn.com/") {
        return Err("dalga formu adresi tanınmadı".into());
    }
    let u = {
        let re = regex_lite::Regex::new(r"\.png$").unwrap();
        re.replace(url, ".json").to_string()
    };
    let resp = net::client()
        .get(&u)
        .header("User-Agent", net::UA)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("dalga formu HTTP {}", resp.status().as_u16()));
    }
    let text = resp.text().await.unwrap_or_default();
    let o: Value = serde_json::from_str(&text).unwrap_or(json!({}));
    let samples = o
        .get("samples")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let h = o
        .get("height")
        .and_then(|x| x.as_f64())
        .filter(|x| *x > 0.0)
        .unwrap_or(140.0);
    let mut out: Vec<Value> = Vec::new();
    let len = samples.len();
    if len == 0 {
        return Ok(Value::Array(out));
    }
    for i in 0..n {
        let a = i * len / n;
        let b = std::cmp::max(a + 1, (i + 1) * len / n);
        let mut m = 0.0f64;
        for j in a..std::cmp::min(b, len) {
            m = m.max(samples[j].as_f64().unwrap_or(0.0));
        }
        let val = ((m / h) * 1000.0).floor() / 1000.0;
        out.push(json!(val));
    }
    Ok(Value::Array(out))
}

/// Beğen / beğeniyi kaldır.
pub async fn like(app: &App, id: &str, on: bool) -> Result<(), String> {
    let me = my_id(app).await?;
    let method = if on { "PUT" } else { "DELETE" };
    req(app, method, &format!("/users/{me}/track_likes/{id}"), None).await?;
    if let Some(n) = id.parse::<i64>().ok() {
        if let Some(set) = app.sc.liked_ids.lock().unwrap().as_mut() {
            if on {
                set.insert(n);
            } else {
                set.remove(&n);
            }
        }
    }
    app.library.set_liked(&format!("sc:{id}"), on);
    app.log.add(
        "SYS",
        &format!(
            "SoundCloud: parça {}",
            if on {
                "beğenildi"
            } else {
                "beğeni kaldırıldı"
            }
        ),
    );
    Ok(())
}

/// Takip et / bırak.
pub async fn follow(app: &App, id: &str, on: bool) -> Result<(), String> {
    let method = if on { "POST" } else { "DELETE" };
    req(app, method, &format!("/me/followings/{id}"), None).await?;
    if let Some(n) = id.parse::<i64>().ok() {
        if let Some(set) = app.sc.follow_ids.lock().unwrap().as_mut() {
            if on {
                set.insert(n);
            } else {
                set.remove(&n);
            }
        }
    }
    app.log.add(
        "SYS",
        &format!(
            "SoundCloud: {} ({id})",
            if on {
                "takip edildi"
            } else {
                "takip bırakıldı"
            }
        ),
    );
    Ok(())
}

/// Yorum gönder.
pub async fn comment(app: &App, id: &str, body: &str, at_ms: i64) -> Result<Value, String> {
    if body.trim().is_empty() {
        return Err("yorum boş".into());
    }
    let text: String = body.chars().take(1000).collect();
    let payload = json!({"comment": {"body": text, "timestamp": at_ms.max(0)}});
    let r = req(
        app,
        "POST",
        &format!("/tracks/{id}/comments"),
        Some(&payload),
    )
    .await?;
    app.log.add("SYS", "SoundCloud: yorum gönderildi");
    Ok(r)
}

// ---- akış (çalma/indirme) ----

/// Çözülen SoundCloud akışı. `hls` true ise mpv doğrudan çalar, indirici segmentleri birleştirir.
#[derive(Clone)]
pub struct ScStream {
    pub url: String,
    pub hls: bool,
}

/// SoundCloud CDN adresleri imzalı ve süreli; temkinli önbellek ömrü.
const SC_TTL: Duration = Duration::from_secs(30 * 60);

struct CachedStream {
    st: ScStream,
    at: Instant,
    ttl: Duration,
}

fn stream_cache() -> &'static Mutex<HashMap<String, CachedStream>> {
    static C: OnceLock<Mutex<HashMap<String, CachedStream>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cache_get(sc_id: &str) -> Option<ScStream> {
    let c = stream_cache().lock().unwrap();
    let e = c.get(sc_id)?;
    if e.at.elapsed() < e.ttl {
        Some(e.st.clone())
    } else {
        None
    }
}

fn cache_put(sc_id: &str, st: &ScStream) {
    let mut c = stream_cache().lock().unwrap();
    if c.len() >= 256 {
        c.retain(|_, e| e.at.elapsed() < e.ttl);
    }
    c.insert(
        sc_id.to_string(),
        CachedStream {
            st: st.clone(),
            at: Instant::now(),
            ttl: SC_TTL,
        },
    );
}

/// Başarısız çalmadan sonra önbelleği temizle (imzalı adres süresi dolmuş olabilir).
pub fn forget_stream(sc_id: &str) {
    stream_cache().lock().unwrap().remove(sc_id);
}

/// SoundCloud parçasının çalınabilir akış adresi. Doğrudan dosya (progressive) yoksa şifresiz
/// tam HLS akışına düşer — eski sürümün (Kotlin Sc.stream) ülke/DRM engelini aşan davranışı;
/// yalnızca abr_* uyarlamalı ana listeler ve önizlemeler dışlanır. Hiç tam akış yoksa hata →
/// çağıran YouTube yedeğine düşer (Kotlin Sc.Limited davranışının Rust karşılığı).
/// Aynı parçaya eşzamanlı stream() çağrılarını tek uçuşta birleştir.
fn stream_flight_lock(key: &str) -> std::sync::Arc<tokio::sync::Mutex<()>> {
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

pub async fn stream(app: &App, sc_id: &str) -> Result<ScStream, String> {
    let lock = stream_flight_lock(sc_id);
    let _g = lock.lock().await;
    stream_inner(app, sc_id).await
}

async fn stream_inner(app: &App, sc_id: &str) -> Result<ScStream, String> {
    if let Some(st) = cache_get(sc_id) {
        return Ok(st);
    }
    let t = get(app, &format!("/tracks/{sc_id}")).await?;
    let auth = opt_s(&t, "track_authorization");
    let trs = t
        .get("media")
        .and_then(|m| m.get("transcodings"))
        .and_then(|x| x.as_array())
        .cloned()
        .ok_or("SoundCloud: akış yok")?;
    let proto = |o: &Value| {
        o.get("format")
            .and_then(|f| f.get("protocol"))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string()
    };
    let mime = |o: &Value| {
        o.get("format")
            .and_then(|f| f.get("mime_type"))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string()
    };
    // Tam parça (önizleme değil), şifresiz, abr değil; progressive veya HLS.
    let mut full: Vec<&Value> = trs
        .iter()
        .filter(|o| {
            !boolv(o, "snipped")
                && !opt_s(o, "preset").starts_with("abr")
                && !mime(o).contains("mpegurl")
                && matches!(proto(o).as_str(), "progressive" | "hls")
                && !opt_s(o, "url").is_empty()
        })
        .collect();
    if full.is_empty() {
        return Err(if limited(&t).is_some() {
            "SoundCloud parçası bu bölgede veya hesap türünde tam çalınamıyor".into()
        } else {
            "SoundCloud: şifresiz tam akış yok".into()
        });
    }
    // Önce doğrudan dosya; yoksa en yüksek kalite (hq > sq, AAC > MP3 > Opus, bit hızı).
    let progressive = full.iter().position(|o| proto(o) == "progressive");
    let pick = if let Some(i) = progressive {
        full[i]
    } else {
        full.sort_by(|a, b| stream_rank(b).cmp(&stream_rank(a)));
        full[0]
    };
    let hls = proto(pick) == "hls";
    let mut u = opt_s(pick, "url");
    if u.is_empty() {
        return Err("SoundCloud: akış adresi yok".into());
    }
    if !auth.is_empty() {
        u.push(if u.contains('?') { '&' } else { '?' });
        u.push_str("track_authorization=");
        u.push_str(&auth);
    }
    let resolved = get(app, &u).await?;
    let url = opt_s(&resolved, "url");
    if url.is_empty() {
        return Err("SoundCloud: akış adresi alınamadı".into());
    }
    let st = ScStream { url, hls };
    cache_put(sc_id, &st);
    Ok(st)
}

/// Eski sürüm stream_rank: (hq, codec, bit hızı) — HLS seçenekleri arasında en iyisini seçer.
fn stream_rank(o: &Value) -> (bool, i64, i64) {
    let quality = o.get("quality").and_then(Value::as_str) == Some("hq");
    let mime = o
        .get("format")
        .and_then(|f| f.get("mime_type"))
        .and_then(|x| x.as_str())
        .unwrap_or("");
    let codec = if mime.contains("mp4a") || mime.contains("mp4") {
        3
    } else if mime == "audio/mpeg" {
        2
    } else {
        1
    };
    let preset = opt_s(o, "preset");
    let bitrate = regex_lite::Regex::new(r"(\d+)k")
        .ok()
        .and_then(|rx| rx.captures(&preset))
        .and_then(|cap| cap.get(1))
        .and_then(|m| m.as_str().parse().ok())
        .unwrap_or(0);
    (quality, codec, bitrate)
}

/// SC parçası için YouTube video kimliği (aramayla bul, önbelleğe al). Aday sonuçları
/// başlık benzerliği + sanatçı + süre yakınlığına göre puanlayıp en iyisini seçer; böylece
/// ülke engelindeki yedek, ilk sonuç yanlış olsa bile doğru parçaya düşer.
pub async fn video_for(app: &App, s: Option<&Song>) -> Result<String, String> {
    let s = s.ok_or("şarkı yok")?;
    let sc_id = s.sc_id();
    if let Some(v) = app.sc.yt_map.lock().unwrap().get(&sc_id).cloned() {
        return Ok(v);
    }
    let q = format!("{} {}", s.artist, s.title);
    let entries = extract::search(&q, 8).await?;
    let best = pick_video(&entries, s).ok_or("YouTube'da eşleşme bulunamadı")?;
    app.sc.yt_map.lock().unwrap().insert(sc_id, best.clone());
    let _ = app.sc_yt_store;
    Ok(best)
}

/// Adayları puanla; en yüksek puanlı video kimliğini döndür. Sinyal yoksa ilk sonuç kalır.
fn pick_video(entries: &[extract::Entry], want: &Song) -> Option<String> {
    let wt = norm_text(&want.title);
    let wa = norm_text(&want.artist);
    let wd = want.duration_sec;
    let mut best: Option<(f64, String)> = None;
    for e in entries {
        if e.id.is_empty() {
            continue;
        }
        let mut score = token_overlap(&wt, &norm_text(&e.title)) * 0.6;
        let ea = norm_text(&e.artist);
        if !wa.is_empty() && !ea.is_empty() {
            if ea.contains(&wa) || wa.contains(&ea) {
                score += 0.2;
            } else {
                score += token_overlap(&wa, &ea) * 0.15;
            }
        }
        if wd > 0 && e.dur > 0 {
            let ratio = (wd - e.dur).abs() as f64 / wd as f64;
            if ratio <= 0.03 {
                score += 0.4;
            } else if ratio <= 0.08 {
                score += 0.22;
            } else if ratio <= 0.15 {
                score += 0.08;
            } else {
                score -= ratio.min(0.5);
            }
        }
        if best.as_ref().map(|(b, _)| score > *b).unwrap_or(true) {
            best = Some((score, e.id.clone()));
        }
    }
    best.map(|(_, id)| id)
}

/// Karşılaştırma için metni sadeleştir: küçük harf, harf/rakam dışını boşluğa çevir, boşlukları topla.
fn norm_text(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// `a` sözcüklerinin `b` içinde geçme oranı (0..1); tek harfliler sayılmaz.
fn token_overlap(a: &str, b: &str) -> f64 {
    let wa: Vec<&str> = a.split_whitespace().filter(|w| w.len() > 1).collect();
    let wb: Vec<&str> = b.split_whitespace().filter(|w| w.len() > 1).collect();
    if wa.is_empty() || wb.is_empty() {
        return 0.0;
    }
    let hit = wa.iter().filter(|w| wb.iter().any(|x| x == *w)).count();
    hit as f64 / wa.len() as f64
}

/// Desteklenmeyenler: arayüz çökmesin diye boş sonuç.
pub fn empty_json() -> Value {
    json!({})
}

pub fn empty_songs() -> Value {
    json!([])
}

pub fn fix(s: &str) -> String {
    fix_thumb(s)
}

/// Kitaplık yardımcı (köprüden çağrılmaz; derleyici uyarısını önler).
#[allow(dead_code)]
fn _use_library(l: &Library) -> usize {
    l.playlists().len()
}
