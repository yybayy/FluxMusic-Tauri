//! Discord Rich Presence (masaüstü): o an çalan şarkıyı Discord profilinde gösterir.
#![cfg(not(target_os = "android"))]

use crate::mpv::MpvPlayer;
use discord_rich_presence::{activity, DiscordIpc, DiscordIpcClient};
use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::watch;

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

pub fn spawn(player: Arc<MpvPlayer>) {
    let mode = player.app().prefs.discord.subscribe();
    let id = client_id();
    tokio::spawn(run(
        mode,
        move || player.build_snapshot(),
        move || {
            let mut client = DiscordIpcClient::new(&id);
            client.connect().ok().map(|_| client)
        },
    ));
}

trait Presence {
    fn publish(&mut self, activity: activity::Activity<'_>) -> bool;
    fn clear(&mut self) -> bool;
    fn disconnect(&mut self);
}

impl Presence for DiscordIpcClient {
    fn publish(&mut self, activity: activity::Activity<'_>) -> bool {
        self.set_activity(activity).is_ok()
    }
    fn clear(&mut self) -> bool {
        self.clear_activity().is_ok()
    }
    fn disconnect(&mut self) {
        let _ = self.close();
    }
}

// While disabled the only wake-up source is a preference change.
async fn run<C: Presence>(
    mut mode: watch::Receiver<String>,
    snapshot: impl Fn() -> Value,
    connect: impl Fn() -> Option<C>,
) {
    loop {
        let choice = mode.borrow_and_update().clone();
        if !matches!(choice.as_str(), "general" | "details") {
            if mode.changed().await.is_err() {
                return;
            }
            continue;
        }
        let mut client: Option<C> = None;
        let mut last = None;
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                biased;
                _ = mode.changed() => break,
                _ = interval.tick() => {}
            }
            let snap = snapshot();
            if snap["playing"] != true || (choice == "details" && title(&snap).is_empty()) {
                if let Some(c) = client.as_mut() {
                    if last.take().is_some() && !c.clear() {
                        c.disconnect();
                        client = None;
                    }
                }
                continue;
            }
            let key = if choice == "general" {
                Value::Null
            } else {
                let cur = &snap["cur"];
                serde_json::json!([cur["id"], cur["title"], cur["artist"]])
            };
            if last
                .as_ref()
                .is_some_and(|(prev, time): &(Value, Instant)| {
                    *prev == key || time.elapsed().as_secs() < 4
                })
            {
                continue;
            }
            if client.is_none() {
                client = connect();
            }
            let Some(c) = client.as_mut() else { continue };
            if mode.has_changed().unwrap_or(true) {
                break;
            }
            let ok = if choice == "general" {
                c.publish(
                    activity::Activity::new()
                        .activity_type(activity::ActivityType::Listening)
                        .details("Müzik dinliyor"),
                )
            } else {
                publish_details(c, &snap)
            };
            if ok {
                last = Some((key, Instant::now()));
            } else {
                c.disconnect();
                client = None;
                last = None;
            }
        }
        // Revocation bypasses the normal four-second update limit.
        if let Some(mut c) = client {
            c.clear();
            c.disconnect();
        }
        if mode.has_changed().is_err() {
            return;
        }
    }
}

fn title(snap: &Value) -> &str {
    snap["cur"]["title"].as_str().unwrap_or("").trim()
}

fn publish_details(c: &mut impl Presence, snap: &Value) -> bool {
    let cur = &snap["cur"];
    let title = title(snap);
    let artist = cur
        .get("artist")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let thumb = cur
        .get("thumb")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let pos = snap.get("pos").and_then(Value::as_i64).unwrap_or(0).max(0);
    let dur = snap.get("dur").and_then(Value::as_i64).unwrap_or(0).max(0);
    let is_sc = cur.get("sc").and_then(Value::as_bool).unwrap_or(false)
        || cur
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .starts_with("sc:");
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
    c.publish(act)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};
    use tokio::time::timeout;

    struct Fake(UnboundedSender<Value>);
    impl Presence for Fake {
        fn publish(&mut self, a: activity::Activity<'_>) -> bool {
            self.0.send(json!(a)).is_ok()
        }
        fn clear(&mut self) -> bool {
            self.0.send(json!("clear")).is_ok()
        }
        fn disconnect(&mut self) {
            self.0.send(json!("disconnect")).unwrap();
        }
    }

    #[tokio::test]
    async fn consent_controls_polling_payload_and_cleanup() {
        let (tx, rx) = watch::channel("off".to_owned());
        let (events, mut log) = unbounded_channel();
        let poll = events.clone();
        let task = tokio::spawn(run(
            rx,
            move || {
                poll.send(json!("poll")).unwrap();
                json!({"playing":true,"cur":{"id":"yt:private","title":"Title","artist":"Artist","thumb":"cover"}})
            },
            move || {
                events.send(json!("connect")).unwrap();
                Some(Fake(events.clone()))
            },
        ));
        let quiet = Duration::from_millis(1100);
        assert!(timeout(quiet, log.recv()).await.is_err());
        timeout(Duration::from_secs(3), async {
            for mode in ["details", "general"] {
                tx.send_replace(mode.into());
                if mode == "general" {
                    assert_eq!(log.recv().await.unwrap(), "clear");
                    assert_eq!(log.recv().await.unwrap(), "disconnect");
                }
                assert_eq!(log.recv().await.unwrap(), "poll");
                assert_eq!(log.recv().await.unwrap(), "connect");
                let payload = log.recv().await.unwrap();
                if mode == "details" {
                    assert_eq!(payload["details"], "Title");
                    assert_eq!(payload["state"], "Artist");
                } else {
                    assert_eq!(payload["details"], "Müzik dinliyor");
                    for field in ["state", "assets", "buttons", "timestamps"] {
                        assert!(payload[field].is_null());
                    }
                }
            }
            tx.send_replace("off".into());
            assert_eq!(log.recv().await.unwrap(), "clear");
            assert_eq!(log.recv().await.unwrap(), "disconnect");
        })
        .await
        .unwrap();
        assert!(timeout(quiet, log.recv()).await.is_err());
        drop(tx);
        task.await.unwrap();
    }

    #[tokio::test]
    async fn missing_discord_is_nonfatal() {
        let (tx, rx) = watch::channel("general".to_owned());
        let (attempt, mut log) = unbounded_channel();
        let task = tokio::spawn(run(
            rx,
            || json!({"playing": true}),
            move || {
                attempt.send(()).unwrap();
                None::<Fake>
            },
        ));
        timeout(Duration::from_secs(2), log.recv())
            .await
            .unwrap()
            .unwrap();
        tx.send_replace("off".into());
        drop(tx);
        task.await.unwrap();
    }
}
