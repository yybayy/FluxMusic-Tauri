// Köprü katmanı: Kotlin `desktop/Bridge.kt`'nin Rust karşılığı.
//
// Arayüz (`app.js`) `window.FM[ad](...)` çağırır; `fm-shim.js` bunu
// `POST /fm/<ad>` + `X-FM-Token` olarak iletir. Uzun (async) işlerde dizinin
// 0. elemanı callback kimliğidir; gerçek argümanlar 1. indexten başlar. Kısa
// (senkron) işlerde 0. indeks gerçek ilk argümandır. Dönüş: (tür, metin) —
// tür "s" metin, "n" sayı, "b" mantıksal, "v" yok.
use crate::ctx::App;
use crate::library::Song;
use crate::mpv::MpvPlayer;
use crate::util::{abool, af64};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// Telefondaki "yerel müzik" karşılığı: seçilen klasördeki (yoksa ~/Music) ses dosyaları.
pub mod localmusic {
    use crate::ctx::App;
    use crate::library::Song;
    use crate::util::now_ms;
    use std::collections::HashSet;
    use std::path::{Path, PathBuf};

    const EXT: [&str; 8] = ["mp3", "flac", "m4a", "ogg", "opus", "wav", "aac", "webm"];

    pub fn root(app: &App) -> PathBuf {
        let d = app.prefs.get("localDir");
        if !d.is_empty() {
            let p = PathBuf::from(&d);
            if p.is_dir() {
                return p;
            }
        }
        dirs::home_dir().unwrap_or_default().join("Music")
    }

    /// Klasörü tara; uygulamanın indirdiği dosyalar zaten kitaplıkta olduğu için atlanır.
    pub fn scan(app: &App, root: &Path) -> Vec<Song> {
        let downloaded: HashSet<String> = app
            .library
            .all()
            .iter()
            .filter(|s| s.is_remote())
            .filter_map(|s| s.file.clone())
            .collect();
        let mut out = Vec::new();
        walk(root, &downloaded, &mut out);
        out
    }

    fn walk(dir: &Path, downloaded: &HashSet<String>, out: &mut Vec<Song>) {
        let rd = match std::fs::read_dir(dir) {
            Ok(r) => r,
            Err(_) => return,
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let path = e.path();
            if path.is_dir() {
                walk(&path, downloaded, out);
                continue;
            }
            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_lowercase();
            if !EXT.contains(&ext.as_str()) {
                continue;
            }
            let abs = path.to_string_lossy().to_string();
            if downloaded.contains(&abs) {
                continue;
            }
            let base = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            let (artist, title) = match base.split_once(" - ") {
                Some((a, t)) => (a.trim().to_string(), t.trim().to_string()),
                None => (String::new(), base.trim().to_string()),
            };
            let added = e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or_else(now_ms);
            let mut s = Song::new(format!("local:{abs}"), title, artist, 0, String::new());
            s.file = Some(abs);
            s.added_at = added;
            out.push(s);
        }
    }
}

use localmusic as lm;

pub struct Bridge {
    pub app: Arc<App>,
    pub player: Arc<MpvPlayer>,
    pub version: String,
    #[cfg(windows)]
    pub window: std::sync::OnceLock<tauri::WebviewWindow>,
}

impl Bridge {
    pub fn new(app: Arc<App>, player: Arc<MpvPlayer>, version: String) -> Bridge {
        Bridge {
            app,
            player,
            version,
            #[cfg(windows)]
            window: std::sync::OnceLock::new(),
        }
    }

    /// Uzun işler (ağ): arayüz FMcb(req, sonuç) bekler.
    pub fn is_async(name: &str) -> bool {
        matches!(
            name,
            "search"
                | "searchAll"
                | "ytSuggest"
                | "ytExplore"
                | "importLink"
                | "openList"
                | "openYt"
                | "home"
                | "similar"
                | "artist"
                | "ytSubscription"
                | "ytCollection"
                | "ytRate"
                | "syncAccount"
                | "syncList"
                | "scanLocal"
                | "login"
                | "scLogin"
                | "scSync"
                | "pickDlDir"
                | "pickLocalDir"
                | "scTrack"
                | "scResolve"
                | "listenStats"
                | "playHistory"
                | "clearHistory"
                | "scListCard"
                | "scMore"
                | "scLibrary"
                | "scFollow"
                | "scComments"
                | "scWave"
                | "scLike"
                | "scComment"
                | "scFeed"
                | "lyrics"
        )
    }

    // --- senkron çağrı ---------------------------------------------------------

    /// Kısa işler. Bilinmeyen ad → `Err(())` (sunucu 404 döner).
    pub fn call_sync(&self, name: &str, a: &[Value]) -> Result<(String, String), ()> {
        let app = &self.app;
        let player = &self.player;
        let lib = &app.library;
        let s = |i: usize| ostr(a, i);
        let n = |i: usize| af64(a, i) as i32;
        let l = |i: usize| af64(a, i) as i64;
        let text = |v: String| ("s".to_string(), v);
        let num = |v: i64| ("n".to_string(), v.to_string());
        let void = || ("v".to_string(), String::new());

        let out: (String, String) = match name {
            #[cfg(windows)]
            "playerMini" => {
                let enabled = a.first().and_then(Value::as_bool).ok_or(())?;
                let ok = self.window.get().is_some_and(|w| crate::mini_window::change(w, enabled));
                ("b".to_string(), ok.to_string())
            }
            #[cfg(windows)]
            "playerFullscreen" => {
                let enabled = a.first().and_then(Value::as_bool).ok_or(())?;
                // Tao stores WINDOWPLACEMENT and selects the current monitor.
                let ok = self.window.get().is_some_and(|w| w.set_fullscreen(enabled).is_ok());
                ("b".to_string(), ok.to_string())
            }
            "version" => text(self.version.clone()),
            "state" => text(self.state()),
            "queue" => {
                let arr: Vec<Value> = player
                    .queue_ids()
                    .iter()
                    .map(|id| {
                        let mut v = app
                            .library
                            .get(id)
                            .map(|s| s.ui_json())
                            .unwrap_or_else(|| json!({"id": id, "title": id, "artist": ""}));
                        if let Some(m) = v.as_object_mut() {
                            m.insert("auto".into(), json!(player.is_auto(id)));
                        }
                        v
                    })
                    .collect();
                text(Value::Array(arr).to_string())
            }

            // çalma
            // Dokunma anında bir sonraki akış adresini ısıt (arayüz beklemez).
            "warm" => {
                player.warm(&s(1));
                void()
            }
            "replayCurrent" => {
                player.replay_current(l(0));
                void()
            }
            "play" => {
                player.play();
                void()
            }
            "pause" => {
                player.pause();
                void()
            }
            "toggle" => {
                player.toggle();
                void()
            }
            "next" => {
                if !player.has_next() && player.suggestions.can_skip() {
                    player.suggestions.skip();
                } else {
                    player.next();
                }
                void()
            }
            "prev" => {
                player.prev();
                void()
            }
            "seek" => {
                player.seek(l(0));
                void()
            }
            "setSpeed" => {
                player.set_speed(af64(a, 0));
                void()
            }
            "jump" => {
                player.jump(n(0) as i64);
                void()
            }
            // Video katmanı: büyük oynatıcıdaki kapak alanının ekran dikdörtgeni.
            // visible=1 iken mpv video penceresi bu alana yerleşir; 0 ise gizlenir.
            "videoRect" => {
                let vis = a
                    .first()
                    .map(|v| v.as_bool().unwrap_or(false) || v.as_i64().unwrap_or(0) != 0)
                    .unwrap_or(false);
                player.set_video_rect(
                    vis,
                    af64(a, 1) as i32,
                    af64(a, 2) as i32,
                    af64(a, 3) as i32,
                    af64(a, 4) as i32,
                    af64(a, 5),
                );
                void()
            }
            "repeat" => {
                player.cycle_repeat();
                void()
            }
            "setVolume" => {
                let v = n(0).clamp(0, 130);
                player.set_volume(v);
                app.prefs.set("volume", &v.to_string());
                void()
            }

            // sıra
            "enqueue" => {
                let songs = parse_songs(app, &s(0));
                let ids: Vec<String> = songs.iter().map(|x| x.id.clone()).collect();
                let mode = s(1);
                if mode != "replace" && mode != "shuffle" && mode != "suggest" {
                    auto_download(app, &ids);
                }
                for id in &ids {
                    player.unmark_auto(id);
                }
                player.enqueue(ids.clone(), &mode, n(2) as i64);
                num(ids.len() as i64)
            }
            "move" => {
                player.move_item(n(0) as i64, n(1) as i64);
                void()
            }
            "remove" => {
                player.remove(n(0) as i64);
                void()
            }
            "clearUpcoming" => {
                player.clear_upcoming();
                void()
            }
            "clearQueue" => {
                player.clear();
                void()
            }
            "shuffleUpcoming" => {
                player.shuffle_upcoming();
                void()
            }
            "saveQueue" => {
                let pid = lib.create_playlist(&s(0), player.queue_ids());
                crate::remote::created(app, &pid, &app.prefs.get("mode"));
                text(pid)
            }

            // Telefonda giriş: Kotlin giriş penceresini açar, sonuç nativeEvent ile gelir.
            "mLogin" => {
                #[cfg(target_os = "android")]
                {
                    let service = s(0);
                    let service = if service == "soundcloud" { "soundcloud" } else { "youtube" };
                    crate::mobile::open_login(service);
                }
                void()
            }

            // kitaplık
            "library" => {
                let mut all = lib.all();
                all.sort_by(|x, y| y.added_at.cmp(&x.added_at));
                text(songs_json(&all))
            }
            "remember" => num(parse_songs(app, &s(0)).len() as i64),
            "like" => {
                let id = s(0);
                let on = abool(a, 1);
                let artist = lib.get(&id).map(|x| x.artist).unwrap_or_default();
                lib.set_liked(&id, on);
                app.taste.record_like(&id, &artist, on);
                // Desktop account writes require an explicit revision via ytRate.
                if cfg!(target_os = "android") || !id.starts_with("yt:") {
                    crate::remote::like(app, &id, on);
                }
                void()
            }
            "deleteDownload" => {
                lib.delete_download(&s(0));
                void()
            }
            "forget" => {
                lib.forget(&s(0));
                void()
            }
            "stats" => {
                let all = lib.all();
                let o = json!({
                    "songs": all.len(),
                    "downloaded": all.iter().filter(|s| s.is_remote() && s.offline()).count(),
                    "local": all.iter().filter(|s| s.is_local()).count(),
                    "bytes": lib.used_bytes(),
                });
                text(o.to_string())
            }

            // listeler
            "playlists" => {
                let mut arr = Vec::new();
                for p in lib.playlists() {
                    let songs: Vec<Song> = p.rows.iter().filter_map(|r| lib.get(&r.id)).collect();
                    arr.push(json!({
                        "id": p.id,
                        "name": p.name,
                        "count": songs.len(),
                        "yt": p.src.is_some(),
                        "sc": p.src.as_deref().map(|x| x.starts_with("sc:")).unwrap_or(false),
                        "dl": songs.iter().filter(|s| s.offline()).count(),
                        "cover": format!("pl:{}", p.id),
                        "coverV": lib.cover_version(&p),
                        "custom": lib.cover_file(&p.id).exists(),
                        "src": p.src,
                        "ids": p.ids(),
                    }));
                }
                text(Value::Array(arr).to_string())
            }
            "playlist" => match lib.playlist(&s(0)) {
                Some(p) => {
                    let songs: Vec<Value> = p.rows.iter().enumerate().filter_map(|(i, row)| {
                        let mut song = lib.get(&row.id)?.ui_json();
                        song["playlistIndex"] = json!(i);
                        song["setVideoId"] = json!(row.set_video_id);
                        Some(song)
                    }).collect();
                    let o = json!({
                        "id": p.id,
                        "name": p.name,
                        "yt": p.src.is_some(),
                        "sc": p.src.as_deref().map(|x| x.starts_with("sc:")).unwrap_or(false),
                        "cover": format!("pl:{}", p.id),
                        "coverV": lib.cover_version(&p),
                        "custom": lib.cover_file(&p.id).exists(),
                        "songs": songs,
                    });
                    text(o.to_string())
                }
                None => text("null".to_string()),
            },
            "createPlaylist" => {
                let ids: Vec<String> = parse_songs(app, &s(1))
                    .iter()
                    .map(|x| x.id.clone())
                    .collect();
                auto_download(app, &ids);
                let pid = lib.create_playlist(&s(0), ids);
                crate::remote::created(app, &pid, &app.prefs.get("mode"));
                text(pid)
            }
            "addToPlaylist" => {
                let ids: Vec<String> = parse_songs(app, &s(1))
                    .iter()
                    .map(|x| x.id.clone())
                    .collect();
                auto_download(app, &ids);
                let add = ids.clone();
                let mut added: Vec<String> = Vec::new();
                lib.edit_playlist(&s(0), |p| {
                    // Aynı şarkı iki kez eklenmesin (Yinelenen kayıt olmasın).
                    for id in add.iter() {
                        if !p.rows.iter().any(|r| &r.id == id) {
                            p.rows.push(id.clone().into());
                            added.push(id.clone());
                        }
                    }
                    true
                });
                crate::remote::added(app, &s(0), &added);
                num(added.len() as i64)
            }
            "plRemove" => {
                let idx = n(1) as usize;
                let mut gone = None;
                lib.edit_playlist(&s(0), |p| {
                    gone = p.remove_row(idx, &s(2), &s(3));
                    true
                });
                if let Some(row) = gone {
                    crate::remote::removed(app, &s(0), &row.id, row.set_video_id);
                    num(1)
                } else {
                    num(0)
                }
            }
            "plMove" => {
                let from = n(1) as usize;
                let to = n(2) as usize;
                lib.edit_playlist(&s(0), |p| {
                    if from < p.rows.len() && to < p.rows.len() {
                        let it = p.rows.remove(from);
                        p.rows.insert(to, it);
                    }
                    true
                });
                crate::remote::moved(app, &s(0));
                void()
            }
            "plRename" => {
                let nm = s(1);
                lib.edit_playlist(&s(0), |p| {
                    p.name = nm.clone();
                    true
                });
                crate::remote::renamed(app, &s(0), &s(1));
                void()
            }
            "plDelete" => {
                crate::remote::deleting(app, &s(0));
                lib.edit_playlist(&s(0), |_p| false);
                void()
            }
            "removeCover" => {
                let _ = std::fs::remove_file(lib.cover_file(&s(0)));
                lib.bump();
                void()
            }
            "pickCover" => {
                let pid = s(0);
                let dest = lib.cover_file(&pid);
                let app2 = self.app.clone();
                crate::spawn(async move {
                    if let Some(src) = crate::desktop::pick_image("Liste kapağı").await {
                        // Not: JPEG dönüşümü yok; seçilen dosya olduğu gibi kopyalanır.
                        if std::fs::copy(&src, &dest).is_err() {
                            app2.log.add("ERR", "kapak seçilemedi");
                        }
                        app2.library.bump();
                    }
                });
                void()
            }

            // indirme
            "download" => {
                let ids: Vec<String> = parse_songs(app, &s(0))
                    .iter()
                    .map(|x| x.id.clone())
                    .collect();
                num(crate::downloads::enqueue(app, ids) as i64)
            }
            "downloads" => text(app.downloads.json().to_string()),
            "dlCancel" => {
                app.downloads.cancel_all();
                void()
            }
            "dlClear" => {
                app.downloads.clear_finished();
                void()
            }

            // öneriler
            "suggestions" => text(player.suggestions.json()),
            "suggestChips" => text(player.suggestions.chips_json()),
            "refreshSuggestions" => {
                player.suggestions.refresh();
                void()
            }
            "setSuggestChip" => {
                player.suggestions.set_chip(n(0));
                void()
            }

            // hesap
            "account" => text(crate::ytmusic::account_json(app).to_string()),
            "logout" => {
                crate::ytmusic::logout(app);
                #[cfg(not(target_os = "android"))]
                crate::browserlogin::forget(app, "youtube");
                #[cfg(target_os = "android")]
                crate::mobile::clear_cookies();
                void()
            }
            "scAccount" => text(app.sc.json(app).to_string()),
            "loginCancel" => {
                #[cfg(not(target_os = "android"))]
                crate::browserlogin::cancel();
                void()
            }
            "scLogout" => {
                app.sc.logout(app);
                #[cfg(not(target_os = "android"))]
                crate::browserlogin::forget(app, "soundcloud");
                #[cfg(target_os = "android")]
                crate::mobile::clear_cookies();
                void()
            }
            "dirs" => {
                let dl = lib.music_dir.lock().unwrap().to_string_lossy().to_string();
                let local = lm::root(app).to_string_lossy().to_string();
                let o = json!({
                    "dl": dl,
                    "local": local,
                });
                text(o.to_string())
            }

            // ayarlar
            "prefs" => text(app.prefs.json().to_string()),
            "setPref" => {
                let k = s(0);
                let v = s(1);
                app.prefs.set(&k, &v);
                if k == "hiddenRecommendations" {
                    player.suggestions.filter_pending(&v);
                }
                if k == "normalize" || k == "gapless" || k == "crossfadeSecs" {
                    player.apply_audio_prefs();
                }
                void()
            }
            "setAb" => {
                player.set_ab(&s(0), l(1));
                void()
            }
            "applyAudioPrefs" => {
                player.apply_audio_prefs();
                void()
            }

            // güncelleme
            "checkUpdate" => {
                crate::updater::check();
                void()
            }
            "installUpdate" => {
                crate::updater::install();
                void()
            }
            "restartApp" => {
                crate::updater::restart();
                void()
            }
            // Pencere kapanırken: sıra kaydedilsin, mpv kapansın.
            "quit" => {
                let p = player.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(150));
                    p.stop();
                    std::process::exit(0);
                });
                void()
            }

            // teşhis, olaylar
            "boot" => {
                app.log.add("SYS", &format!("arayüz: {}", s(0)));
                void()
            }
            "touch" => void(),
            "jsError" => {
                app.log
                    .add("JS", &s(0).chars().take(400).collect::<String>());
                void()
            }
            "logs" => {
                let mut arr = Vec::new();
                for li in app.log.since(l(0)) {
                    arr.push(json!({
                        "id": li.id, "t": li.time, "tag": li.tag, "msg": li.text,
                    }));
                }
                text(Value::Array(arr).to_string())
            }
            "clearLogs" => {
                app.log.clear();
                void()
            }

            _ => return Err(()),
        };
        Ok(out)
    }

    /// Oynatıcı anlık görüntüsü + tüm revizyonlar (Kotlin `state()`).
    fn state(&self) -> String {
        let app = &self.app;
        let player = &self.player;
        let mut o = player.build_snapshot();
        if let Value::Object(ref mut m) = o {
            m.insert("qrev".into(), json!(player.qrev()));
            m.insert("lrev".into(), json!(app.library.rev.load(Ordering::SeqCst)));
            m.insert("drev".into(), json!(app.downloads.rev()));
            m.insert("dlActive".into(), json!(app.downloads.active() as i64));
            m.insert("online".into(), json!(crate::net::online()));
            m.insert("arev".into(), json!(app.account.rev()));
            m.insert(
                "ytReady".into(),
                json!(app.account.ready.load(Ordering::SeqCst)),
            );
            m.insert("screv".into(), json!(app.sc.rev()));
            m.insert("scSyncing".into(), json!(app.sc.syncing()));
            m.insert("srev".into(), json!(player.suggestions.rev()));
            m.insert("syncing".into(), json!(app.account.syncing()));
            m.insert("update".into(), crate::updater::json());
        }
        o.to_string()
    }

    // --- uzun (async) çağrı -----------------------------------------------------

    /// Gövde: `{"ok":true,"data":...}` / `{"ok":false,"error":...}`.
    pub async fn call_async(&self, name: &str, a: &[Value]) -> String {
        let app = &self.app;
        let r: Result<Value, String> = match name {
            "search" => {
                if ostr(a, 3) == "sc" {
                    let q = ostr(a, 1);
                    let f = ostr(a, 2);
                    crate::sc::search_json(app, &q, &f).await
                } else {
                    let q = ostr(a, 1);
                    let m = ostr(a, 2);
                    crate::ytmusic::search(app, &q, &m).await
                }
            }
            "ytSuggest" => crate::ytmusic::discovery::suggest(app, &ostr(a, 1)).await,
            "ytExplore" => {
                crate::ytmusic::discovery::explore(app, &ostr(a, 1), &ostr(a, 2)).await
            }
            "searchAll" => {
                let q = ostr(a, 1);
                if ostr(a, 2) == "sc" {
                    crate::sc::search_all(app, &q).await
                } else {
                    crate::ytmusic::search_all(app, &q).await
                }
            }
            "importLink" => {
                let u = ostr(a, 1);
                crate::ytmusic::import_link(&u).await
            }
            "openList" => {
                let r = ostr(a, 1);
                if r.starts_with("sc:") {
                    crate::sc::open_list(app, r.trim_start_matches("sc:")).await
                } else {
                    crate::ytmusic::import_link(&r).await
                }
            }
            "openYt" => {
                let id = ostr(a, 1);
                if id.starts_with("sc:") {
                    crate::sc::open_list(app, id.trim_start_matches("sc:")).await
                } else if id.starts_with("MPRE") {
                    crate::ytmusic::album(app, &id).await
                } else if id.starts_with("UC") || id.starts_with("VL") || id.starts_with("RD") {
                    crate::ytmusic::open_section(app, &id, &ostr(a, 2), &ostr(a, 3), &ostr(a, 4)).await
                } else {
                    match crate::ytmusic::open_list(app, &id).await {
                        Ok(v) => Ok(v),
                        Err(e) => {
                            app.log.add(
                                "SYS",
                                &format!("liste API'den açılamadı ({e}), NewPipe deneniyor"),
                            );
                            let url = format!("https://www.youtube.com/playlist?list={id}");
                            crate::ytmusic::import_link(&url).await
                        }
                    }
                }
            }
            "home" => {
                if ostr(a, 1) == "sc" {
                    crate::sc::home(app).await
                } else {
                    let p = ostr(a, 2);
                    let opt = if p.is_empty() { None } else { Some(p.as_str()) };
                    crate::ytmusic::home(app, opt).await
                }
            }
            "similar" => {
                let v = ostr(a, 1);
                crate::ytmusic::similar(app, &v).await
            }
            "artist" => {
                let id = ostr(a, 1);
                if id.starts_with("sc:") {
                    crate::sc::artist(app, id.trim_start_matches("sc:")).await
                } else {
                    crate::ytmusic::artist(app, &id).await
                }
            }
            "ytCollection" | "ytRate" => {
                crate::ytmusic::collection::request(app, name, a).await
            }
            "ytSubscription" => {
                match tokio::time::timeout(
                    std::time::Duration::from_secs(35),
                    crate::ytmusic::subscription::request(app, a),
                ).await {
                    Ok(result) => result,
                    Err(_) => Err("Abonelik işlemi zaman aşımına uğradı. Durumu yeniden kontrol et.".into()),
                }
            }
            "syncAccount" => crate::ytmusic::sync_all(app).await,
            "syncList" => {
                let pid = ostr(a, 1);
                match app.library.playlist(&pid) {
                    None => Err("liste yok".to_string()),
                    Some(p) => match p.src {
                        None => Err("bu liste bir hesaptan gelmemiş".to_string()),
                        Some(src) => {
                            if src.starts_with("sc:") {
                                crate::sc::sync_one(app, src.trim_start_matches("sc:"), None)
                                    .await
                                    .map(|n| json!({"songs": n}))
                            } else {
                                let id = src.trim_start_matches("yt:").to_string();
                                crate::ytmusic::sync_one(app, &id, None, None)
                                    .await
                                    .map(|n| json!({"songs": n}))
                            }
                        }
                    },
                }
            }
            "scanLocal" => Ok(json!({
                "count": app.library.replace_local(lm::scan(app, &lm::root(app))),
            })),
            "login" | "scLogin" => {
                #[cfg(target_os = "android")]
                {
                    crate::mobile::open_login(if name == "login" { "youtube" } else { "soundcloud" });
                    return json!({"ok": true, "pending": true}).to_string();
                }
                #[cfg(not(target_os = "android"))]
                {
                    let ok = if name == "login" {
                        crate::browserlogin::login_youtube(app).await
                    } else {
                        crate::browserlogin::login_soundcloud(app).await
                    };
                    Ok(json!({"ok": ok}))
                }
            }
            "scSync" => crate::sc::sync_all(app).await,
            "pickDlDir" => {
                let start = app
                    .library
                    .music_dir
                    .lock()
                    .unwrap()
                    .to_string_lossy()
                    .to_string();
                let d = crate::desktop::pick_folder("İndirme klasörü", &start).await;
                if let Some(ref p) = d {
                    let _ = app.library.set_music_dir(PathBuf::from(p));
                }
                Ok(json!({"path": d}))
            }
            "pickLocalDir" => {
                let start = lm::root(app).to_string_lossy().to_string();
                let d = crate::desktop::pick_folder("Yerel müzik klasörü", &start).await;
                match d {
                    None => Ok(json!({"path": null})),
                    Some(p) => {
                        app.prefs.set("localDir", &p);
                        let count = app.library.replace_local(lm::scan(app, &PathBuf::from(&p)));
                        Ok(json!({"path": p, "count": count}))
                    }
                }
            }
            "scTrack" => {
                let id = ostr(a, 1);
                crate::sc::track(app, id.trim_start_matches("sc:")).await
            }
            "scResolve" => {
                let u = ostr(a, 1);
                crate::sc::resolve_track(app, &u).await
            }
            "listenStats" => serde_json::from_str(&ostr(a, 1))
                .map(|bounds| app.history.stats(bounds, &ostr(a, 2)))
                .map_err(|_| "Geçersiz tarih aralığı".to_string()),
            "playHistory" => Ok(app.history.recent(100)),
            "clearHistory" => {
                app.history.clear();
                Ok(json!({"ok": true}))
            }
            "scListCard" => {
                let id = ostr(a, 1);
                crate::sc::list_card(app, id.trim_start_matches("sc:")).await
            }
            "scMore" => {
                let u = ostr(a, 1);
                crate::sc::more(app, &u).await
            }
            "scLibrary" => crate::sc::library(app).await,
            "scFollow" => {
                let id = ostr(a, 1);
                let on = ostr(a, 2) == "true";
                crate::sc::follow(app, id.trim_start_matches("sc:"), on)
                    .await
                    .map(|_| json!({"ok": true}))
            }
            "scComments" => {
                let id = ostr(a, 1);
                crate::sc::comments(app, id.trim_start_matches("sc:")).await
            }
            "scWave" => {
                let u = ostr(a, 1);
                crate::sc::waveform(app, &u, 180).await
            }
            "scLike" => {
                let id = ostr(a, 1);
                let on = abool(a, 2);
                crate::sc::like(app, id.trim_start_matches("sc:"), on)
                    .await
                    .map(|_| json!({"liked": on}))
            }
            "scComment" => {
                let id = ostr(a, 1);
                let body = ostr(a, 2);
                let at = af64(a, 3) as i64;
                crate::sc::comment(app, id.trim_start_matches("sc:"), &body, at).await
            }
            "scFeed" => crate::sc::feed(app, 60).await,
            "lyrics" => {
                let id = ostr(a, 1);
                let title = ostr(a, 2);
                let artist = ostr(a, 3);
                let ms = af64(a, 4) as i64;
                let source = ostr(a, 5);
                let refresh = a.get(6).and_then(Value::as_bool).unwrap_or(false);
                Ok(crate::lyrics::fetch(app, &id, &title, &artist, ms, &source, refresh).await)
            }
            _ => Err(format!("bilinmeyen: {name}")),
        };
        match r {
            Ok(v) => json!({"ok": true, "data": v}).to_string(),
            Err(e) => {
                app.log.add("ERR", &e);
                json!({"ok": false, "error": e}).to_string()
            }
        }
    }
}

/// JSON değerini Kotlin `optString` gibi metne çevir ("" / "true" / "12" / metin).
fn ostr(a: &[Value], i: usize) -> String {
    match a.get(i) {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(v) => v.to_string(),
    }
}

/// Şarkı JSON dizisi (arayüz biçimi).
fn songs_json(list: &[Song]) -> String {
    Value::Array(list.iter().map(|s| s.ui_json()).collect()).to_string()
}

/// Arayüzden gelen şarkılar → kitaplığa kaydedilmiş Song'lar (Android ile aynı).
fn parse_songs(app: &App, js: &str) -> Vec<Song> {
    let v: Value = serde_json::from_str(js).unwrap_or(Value::Array(Vec::new()));
    let arr = v.as_array().cloned().unwrap_or_default();
    let list: Vec<Song> = arr
        .iter()
        .filter_map(|o| {
            let id = o.get("id").and_then(|x| x.as_str())?.to_string();
            let mut song = app.library.get(&id).unwrap_or_else(|| {
                Song::new(
                    id,
                    o.get("title")
                        .and_then(|x| x.as_str())
                        .unwrap_or("?")
                        .to_string(),
                    o.get("artist")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                    o.get("dur").and_then(|x| x.as_i64()).unwrap_or(0),
                    o.get("thumb")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                )
            });
            // Eski kayıtta sanatçı yerine izlenme sayısı yazılmışsa düzelt.
            if let Some(ar) = o.get("artist").and_then(|x| x.as_str()) {
                if !ar.is_empty() && (song.artist.is_empty() || crate::ytmusic::is_views_token(&song.artist)) {
                    song.artist = ar.to_string();
                }
            }
            // Arayüzden gelen video işareti ("wide") kitaplığa da işlensin.
            #[cfg(target_os = "android")]
            if let Some(video) = o.get("musicVideo").and_then(Value::as_bool) {
                song.video = video;
                if matches!(song.artist.trim(), "" | "-" | "—") {
                    if let Some(artist) = o.get("artist").and_then(Value::as_str) {
                        song.artist = artist.trim().to_string();
                    }
                }
                if !video && crate::thumbs::is_video_thumb(&song.thumb) {
                    if let Some(cover) = o.get("thumb").and_then(Value::as_str).filter(|t| !t.is_empty()) {
                        song.thumb = cover.to_string();
                    }
                }
            }
            #[cfg(not(target_os = "android"))]
            if o.get("wide").and_then(|x| x.as_bool()).unwrap_or(false)
                || o.get("video").and_then(|x| x.as_bool()).unwrap_or(false)
            {
                song.video = true;
            }
            Some(song)
        })
        .collect();
    app.library.upsert_all(list)
}

fn auto_download(app: &Arc<App>, ids: &[String]) {
    let mode = app.prefs.get("autoDl");
    if mode == "always" || (mode == "wifi" && crate::net::unmetered()) {
        crate::downloads::enqueue(app, ids.to_vec());
    }
}
