// Last.fm tarayıcı yetkilendirmesi + scrobble (Kotlin LastFm).
use crate::ctx::App;
use crate::library::Song;
use crate::net;
use crate::util::now_ms;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

struct State {
    current_id: Option<String>,
    previous_pos: i64,
    listened_ms: i64,
    now_playing_sent: bool,
    scrobbled: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn reset(app: &App) {
    *STATE.lock().unwrap() = Some(State {
        current_id: None,
        previous_pos: -1,
        listened_ms: 0,
        now_playing_sent: false,
        scrobbled: false,
    });
    let _ = app;
}

pub fn status(app: &App) -> Value {
    let store = &app.lastfm_secure;
    let get = |k: &str| store.as_ref().and_then(|s| s.get(k)).unwrap_or_default();
    let user = get("username");
    json!({
        "connected": !user.is_empty() && !get("session").is_empty(),
        "username": user,
        "configured": !get("apiKey").is_empty() && !get("secret").is_empty(),
        "enabled": app.prefs.get("lastFmEnabled") == "true",
        "pending": !get("pendingToken").is_empty(),
        "secureAvailable": store.is_some(),
    })
}

async fn request(
    app: &App,
    fields: &BTreeMap<String, String>,
    secret: &str,
) -> Result<Value, String> {
    let signed: String = fields
        .iter()
        .map(|(k, v)| format!("{k}{v}"))
        .collect::<String>()
        + secret;
    let digest = md5::compute(signed.as_bytes());
    let sig = format!("{digest:x}");
    let mut form: Vec<(String, String)> =
        fields.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    form.push(("api_sig".into(), sig));
    form.push(("format".into(), "json".into()));
    let resp = net::client()
        .post("https://ws.audioscrobbler.com/2.0/")
        .header("User-Agent", "FluxTube/1.0")
        .form(&form)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let code = resp.status().as_u16();
    let body = resp.text().await.unwrap_or_default();
    if code < 200 || code >= 300 {
        return Err(format!("Last.fm HTTP {code}"));
    }
    let v: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    if v.get("error").is_some() {
        return Err(format!(
            "Last.fm API {}",
            v.get("error").and_then(|x| x.as_i64()).unwrap_or(0)
        ));
    }
    let _ = app;
    Ok(v)
}

fn enc(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
}

pub async fn begin_auth(app: &App, api_key: &str, secret: &str) -> Result<String, String> {
    let store = app
        .lastfm_secure
        .as_ref()
        .ok_or("Bu cihazda güvenli anahtar saklama kullanılamıyor")?;
    let key = if api_key.trim().is_empty() {
        store.get("apiKey").unwrap_or_default()
    } else {
        api_key.trim().to_string()
    };
    let sec = if secret.trim().is_empty() {
        store.get("secret").unwrap_or_default()
    } else {
        secret.trim().to_string()
    };
    if key.is_empty() || sec.is_empty() {
        return Err("Önce Last.fm API key ve secret gir".into());
    }
    if key.len() > 200 || sec.len() > 200 {
        return Err("API bilgisi geçersiz".into());
    }
    if key != store.get("apiKey").unwrap_or_default()
        || sec != store.get("secret").unwrap_or_default()
    {
        store.put("session", None);
        store.put("username", None);
    }
    store.put("apiKey", Some(&key));
    store.put("secret", Some(&sec));
    let mut fields = BTreeMap::new();
    fields.insert("method".into(), "auth.getToken".into());
    fields.insert("api_key".into(), key.clone());
    let res = request(app, &fields, &sec).await?;
    let token = res
        .get("token")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    if token.is_empty() {
        return Err("Last.fm onay anahtarı alınamadı".into());
    }
    store.put("pendingToken", Some(&token));
    Ok(format!(
        "https://www.last.fm/api/auth/?api_key={}&token={}",
        enc(&key),
        enc(&token)
    ))
}

pub async fn finish_auth(app: &App) -> Result<Value, String> {
    let store = app
        .lastfm_secure
        .as_ref()
        .ok_or("Bu cihazda güvenli anahtar saklama kullanılamıyor")?;
    let key = store.get("apiKey").unwrap_or_default();
    let secret = store.get("secret").unwrap_or_default();
    let token = store.get("pendingToken").unwrap_or_default();
    if key.is_empty() || secret.is_empty() || token.is_empty() {
        return Err("Önce tarayıcıda Last.fm iznini başlat".into());
    }
    let mut fields = BTreeMap::new();
    fields.insert("method".into(), "auth.getSession".into());
    fields.insert("api_key".into(), key);
    fields.insert("token".into(), token);
    let res = request(app, &fields, &secret).await?;
    let session = res
        .get("session")
        .cloned()
        .ok_or("Last.fm onayı tamamlanamadı; tarayıcıda izin verdiğini kontrol et")?;
    let sk = session
        .get("key")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    if sk.is_empty() {
        return Err("Last.fm oturum anahtarı gelmedi".into());
    }
    store.put("session", Some(&sk));
    store.put(
        "username",
        Some(session.get("name").and_then(|x| x.as_str()).unwrap_or("")),
    );
    store.put("pendingToken", None);
    app.prefs.set("lastFmEnabled", "true");
    app.log.add("SYS", "Last.fm hesabı bağlandı");
    Ok(status(app))
}

pub fn disconnect(app: &App) {
    if let Some(s) = &app.lastfm_secure {
        s.clear();
    }
    app.prefs.set("lastFmEnabled", "false");
    reset(app);
    app.log.add("SYS", "Last.fm bağlantısı kaldırıldı");
}

/// Oynatıcıdan saniyede bir. Ağ işi arka plana atılır.
pub fn tick(app: &Arc<App>, song: Option<Song>, playing: bool, position_ms: i64, duration_ms: i64) {
    let song = match song {
        Some(s) => s,
        None => {
            reset(app);
            return;
        }
    };
    if app.prefs.get("lastFmEnabled") != "true" {
        reset(app);
        return;
    }
    let store = match &app.lastfm_secure {
        Some(s) => s,
        None => return,
    };
    let username = store.get("username").unwrap_or_default();
    if username.is_empty() || store.get("session").unwrap_or_default().is_empty() {
        return;
    }
    let mut send_now = false;
    let mut send_scrobble = false;
    {
        let mut guard = STATE.lock().unwrap();
        let st = guard.get_or_insert_with(|| State {
            current_id: None,
            previous_pos: -1,
            listened_ms: 0,
            now_playing_sent: false,
            scrobbled: false,
        });
        if st.current_id.as_deref() != Some(song.id.as_str()) {
            st.current_id = Some(song.id.clone());
            st.previous_pos = -1;
            st.listened_ms = 0;
            st.now_playing_sent = false;
            st.scrobbled = false;
        }
        let pos = position_ms.max(0);
        if !playing {
            st.previous_pos = pos;
            return;
        }
        if st.previous_pos >= 0 {
            let delta = pos - st.previous_pos;
            if (1..=2500).contains(&delta) {
                st.listened_ms += delta;
            }
        }
        st.previous_pos = pos;
        if !st.now_playing_sent {
            st.now_playing_sent = true;
            send_now = true;
        }
        let duration = if duration_ms > 0 {
            duration_ms
        } else {
            song.duration_sec * 1000
        };
        let threshold = if duration > 0 {
            240_000.min(duration / 2)
        } else {
            240_000
        };
        if !st.scrobbled && st.listened_ms >= threshold {
            st.scrobbled = true;
            send_scrobble = true;
        }
    }
    if send_now || send_scrobble {
        let app2 = app.clone();
        let song2 = song.clone();
        tokio::spawn(async move {
            if send_now {
                if let Err(_) = submit_track(&app2, &song2, false).await {
                    app2.log.add("ERR", "Last.fm now-playing gönderilemedi");
                }
            }
            if send_scrobble {
                match submit_track(&app2, &song2, true).await {
                    Ok(_) => app2.log.add("SYS", "Last.fm scrobble gönderildi"),
                    Err(_) => app2.log.add("ERR", "Last.fm scrobble gönderilemedi"),
                }
            }
        });
    }
}

async fn submit_track(app: &App, song: &Song, scrobble: bool) -> Result<(), String> {
    let store = app.lastfm_secure.as_ref().ok_or("güvenli saklama yok")?;
    let key = store.get("apiKey").unwrap_or_default();
    let secret = store.get("secret").unwrap_or_default();
    let session = store.get("session").unwrap_or_default();
    let method = if scrobble {
        "track.scrobble"
    } else {
        "track.updateNowPlaying"
    };
    let mut fields = BTreeMap::new();
    fields.insert("method".into(), method.into());
    fields.insert("api_key".into(), key);
    fields.insert("sk".into(), session);
    fields.insert("artist".into(), song.artist.clone());
    fields.insert("track".into(), song.title.clone());
    if song.duration_sec > 0 {
        fields.insert("duration".into(), song.duration_sec.to_string());
    }
    if scrobble {
        fields.insert("timestamp".into(), (now_ms() / 1000).to_string());
    }
    request(app, &fields, &secret).await.map(|_| ())
}

pub fn provider_json() -> Value {
    json!({"providers": []})
}
