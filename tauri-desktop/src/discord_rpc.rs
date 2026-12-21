//! Discord Rich Presence (masaüstü): o an çalan şarkıyı Discord profilinde gösterir.
//!
//! Discord istemcisi açık değilse veya uygulama kimliği ayarlanmamışsa sessizce
//! atlanır; uygulama çökmez. Kimlik, `FLUX_DISCORD_CLIENT_ID` ortam değişkeni
//! ile verilebilir; yoksa derleme anında `CARGO_PKG_NAME` ile gelen varsayılan
//! (boş) kullanılır ve özellik kapalı kalır.

#![cfg(not(target_os = "android"))]

use crate::mpv::MpvPlayer;
use discord_rich_presence::{activity, DiscordIpc, DiscordIpcClient};
use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::time::MissedTickBehavior;

/// Varsayılan Discord uygulama kimliği. Discord Developer Portal'dan alınan
/// Application ID buraya yazılabilir; ortam değişkeni bu değeri geçersiz kılar.
const DEFAULT_CLIENT_ID: &str = "1583627878027890730";

fn client_id() -> String {
    if let Ok(v) = std::env::var("FLUX_DISCORD_CLIENT_ID") {
        if !v.trim().is_empty() {
            return v.trim().to_string();
        }
    }
    DEFAULT_CLIENT_ID.to_string()
}

/// Arka plan görevi: Discord IPC'ye bağlanır ve çalan parça değiştikçe etkinliği
/// günceller. Discord kapalıysa periyodik olarak yeniden denener.
pub fn spawn(player: Arc<MpvPlayer>) {
    let id = client_id();
    if id.is_empty() {
        // Kimlik yoksa özelliği sessizce kapat.
        return;
    }
    tokio::spawn(async move {
        let mut client: Option<DiscordIpcClient> = None;
        let mut last_key = String::new();
        let mut last_update: Option<Instant> = None;
        // Hızlı yanıt için 1 sn'de bir kontrol; Discord sınırlaması nedeniyle
        // etkinlik güncellemeleri arasında en az 4 sn beklenir.
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            interval.tick().await;
            // Bağlantı yoksa yeniden dene.
            if client.is_none() {
                let mut c = DiscordIpcClient::new(&id);
                if c.connect().is_ok() {
                    client = Some(c);
                } else {
                    // Discord kapalı: bir sonraki döngüde tekrar dene.
                    continue;
                }
            }

            let snap = player.build_snapshot();
            let playing = snap.get("playing").and_then(Value::as_bool).unwrap_or(false);
            let cur = snap.get("cur").cloned().unwrap_or(Value::Null);
            let title = cur.get("title").and_then(Value::as_str).unwrap_or("").trim();
            let artist = cur.get("artist").and_then(Value::as_str).unwrap_or("").trim();
            let thumb = cur.get("thumb").and_then(Value::as_str).unwrap_or("").trim();
            let pos = snap.get("pos").and_then(Value::as_i64).unwrap_or(0).max(0);
            let dur = snap.get("dur").and_then(Value::as_i64).unwrap_or(0).max(0);
            let is_sc = cur.get("sc").and_then(Value::as_bool).unwrap_or(false)
                || cur.get("id").and_then(Value::as_str).unwrap_or("").starts_with("sc:");
            let platform = if is_sc { "SoundCloud" } else { "YouTube Music" };
            let button_label = format!("Play on {}", platform);
            let id = cur.get("id").and_then(Value::as_str).unwrap_or("").trim();
            let button_url = if is_sc {
                let q = format!("{} {}", title, artist).trim().replace(' ', "+");
                format!("https://soundcloud.com/search?q={}", q)
            } else {
                let vid = id.trim_start_matches("yt:");
                if vid.is_empty() {
                    String::new()
                } else {
                    format!("https://music.youtube.com/watch?v={}", vid)
                }
            };
            let state_text = if artist.is_empty() {
                "FluxMusic".to_string()
            } else {
                artist.to_string()
            };

            // Şarkı/platform/değişiminde güncelle; ilerleme Discord'da otomatik akar.
            let key = format!("{playing}|{title}|{artist}|{platform}");
            let now = Instant::now();
            let can_update = last_update.map(|t| now.duration_since(t).as_secs() >= 4).unwrap_or(true);
            if key == last_key || !can_update {
                continue;
            }

            let c = match client.as_mut() {
                Some(c) => c,
                None => continue,
            };

            if playing && !title.is_empty() {
                let now_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                let start_ts = now_ms - pos;
                let mut ts = activity::Timestamps::new().start(start_ts);
                if dur > 0 {
                    ts = ts.end(start_ts + dur);
                }
                let mut act = activity::Activity::new()
                    .activity_type(activity::ActivityType::Listening)
                    .details(title)
                    .state(&state_text)
                    .timestamps(ts);
                if !button_url.is_empty() {
                    act = act.buttons(vec![activity::Button::new(&button_label, &button_url)]);
                }
                // Kapak küçük resim olarak kullanılır (harici URL). Discord yalnızca
                // erişilebilir HTTPS adreslerini gösterir; boşsa atlanır.
                if !thumb.is_empty() {
                    act = act.assets(
                        activity::Assets::new()
                            .large_image(thumb)
                            .large_text(title)
                            .small_text(platform),
                    );
                }
                if c.set_activity(act).is_err() {
                    // Bağlantı kopmuş olabilir; bir sonraki döngüde yeniden bağlan.
                    let _ = c.close();
                    client = None;
                } else {
                    last_key = key.clone();
                    last_update = Some(Instant::now());
                }
            } else {
                // Çalma yoksa etkinliği temizle.
                let _ = c.clear_activity();
                last_key = key.clone();
                last_update = Some(Instant::now());
            }
        }
    });
}
