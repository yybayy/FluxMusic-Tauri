// Uygulamada yapılan beğeni ve liste değişikliklerini anında hesaba (YouTube Music /
// SoundCloud) yazar; yerel değişiklik hemen, hesaba yazma arka planda. (Kotlin Remote.kt)
use crate::ctx::App;
use crate::library::Song;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// SoundCloud liste yazma uçları bot doğrulaması (captcha) istiyor; onu aşmaya çalışmıyoruz.
/// Beğeni ve takip çalışıyor; bunu bir kez kayıt defterine yaz.
static SC_LIST_NOTED: AtomicBool = AtomicBool::new(false);

fn sc_lists_local_only(app: &App) {
    if SC_LIST_NOTED.swap(true, Ordering::SeqCst) {
        return;
    }
    app.log.add(
        "SYS",
        "SoundCloud listeleri sadece uygulamada değişir: SoundCloud liste düzenlemeyi uygulama dışından engelliyor (beğeniler hesaba yazılıyor)",
    );
}

fn spawn_err(
    app: &Arc<App>,
    what: &str,
    fut: impl Future<Output = Result<(), String>> + Send + 'static,
) {
    if !crate::net::online() {
        app.log
            .add("ERR", &format!("{what}: çevrimdışı, hesaba yazılamadı"));
        return;
    }
    let app2 = app.clone();
    let what = what.to_string();
    tokio::spawn(async move {
        if let Err(e) = fut.await {
            app2.log.add("ERR", &format!("{what}: {e}"));
        }
    });
}

fn yt_ok(app: &App) -> bool {
    app.account.logged_in()
}

fn sc_ok(app: &App) -> bool {
    app.sc.token().is_some()
}

pub fn like(app: &Arc<App>, id: &str, on: bool) {
    let s = match app.library.get(id) {
        Some(s) => s,
        None => return,
    };
    if s.is_yt() && yt_ok(app) {
        let app2 = app.clone();
        let vid = s.video_id();
        spawn_err(app, "YouTube beğeni", async move {
            crate::ytmusic::rate(&app2, &vid, on).await
        });
    } else if s.is_sc() && sc_ok(app) {
        // SoundCloud beğenisi API bot doğrulaması istediğinden yalnızca uygulamada tutulur.
        sc_lists_local_only(app);
    }
}

/// Hesaptaki karşılığı: ("yt"|"sc", liste kimliği) ya da None (sadece bu uygulamada).
fn target(app: &App, pid: &str) -> Option<(String, String)> {
    let p = app.library.playlist(pid)?;
    let src = p.src?;
    if let Some(r) = src.strip_prefix("sc:") {
        if sc_ok(app) {
            return Some(("sc".into(), r.to_string()));
        }
    }
    if let Some(r) = src.strip_prefix("yt:") {
        if yt_ok(app) {
            return Some(("yt".into(), r.to_string()));
        }
    }
    None
}

/// Yeni liste: o anki moda göre (SC modunda SoundCloud'da, yoksa YouTube'da) oluştur ve bağla.
pub fn created(app: &Arc<App>, pid: &str, mode: &str) {
    let p = match app.library.playlist(pid) {
        Some(p) => p,
        None => return,
    };
    let songs: Vec<Song> = p.rows.iter().filter_map(|r| app.library.get(&r.id)).collect();
    if mode == "sc" {
        sc_lists_local_only(app);
    } else if mode != "sc" && yt_ok(app) {
        let app2 = app.clone();
        let name = p.name.clone();
        let pid2 = pid.to_string();
        let vids: Vec<String> = songs
            .iter()
            .filter(|s| s.is_yt())
            .map(|s| s.video_id())
            .collect();
        spawn_err(app, "YouTube listesi", async move {
            let id = crate::ytmusic::create_playlist(&app2, &name, vids).await?;
            let n = name.clone();
            app2.library.edit_playlist(&pid2, |pl| {
                pl.src = Some(format!("yt:{id}"));
                true
            });
            app2.log
                .add("SYS", &format!("“{n}” YouTube Music'te de oluşturuldu"));
            Ok(())
        });
    }
}

/// Ekleme / çıkarma / taşıma sonrası. SoundCloud: sıranın tamamı; YouTube: eklenen / çıkan.
pub fn added(app: &Arc<App>, pid: &str, ids: &[String]) {
    let (kind, rid) = match target(app, pid) {
        Some(t) => t,
        None => return,
    };
    if kind == "sc" {
        sc_lists_local_only(app);
        return;
    }
    if rid == "LM" {
        for id in ids {
            like(app, id, true);
        }
        return;
    }
    let list: Vec<String> = ids
        .iter()
        .filter_map(|i| app.library.get(i))
        .filter(|s| s.is_yt())
        .map(|s| s.video_id())
        .collect();
    if list.is_empty() {
        return;
    }
    let app2 = app.clone();
    spawn_err(app, "YouTube listesine ekleme", async move {
        crate::ytmusic::add_to_playlist(&app2, &rid, list).await
    });
}

pub fn removed(app: &Arc<App>, pid: &str, id: &str, set_id: Option<String>) {
    let (kind, rid) = match target(app, pid) {
        Some(t) => t,
        None => return,
    };
    if kind == "sc" {
        sc_lists_local_only(app);
        return;
    }
    if rid == "LM" {
        like(app, id, false);
        return;
    }
    if let Some(s) = app.library.get(id) {
        if s.is_yt() {
            let app2 = app.clone();
            let vid = s.video_id();
            spawn_err(app, "YouTube listesinden çıkarma", async move {
                crate::ytmusic::remove_from_playlist(&app2, &rid, &vid, set_id.as_deref()).await
            });
        }
    }
}

pub fn moved(app: &Arc<App>, pid: &str) {
    let (kind, _rid) = match target(app, pid) {
        Some(t) => t,
        None => return,
    };
    if kind == "sc" {
        sc_lists_local_only(app); // YouTube'da sıra değişikliği şimdilik yazılmıyor
    }
}

pub fn renamed(app: &Arc<App>, pid: &str, name: &str) {
    let (kind, rid) = match target(app, pid) {
        Some(t) => t,
        None => return,
    };
    if rid == "LM" {
        return;
    }
    if kind == "sc" {
        sc_lists_local_only(app);
    } else {
        let app2 = app.clone();
        let name = name.to_string();
        spawn_err(app, "liste adı", async move {
            crate::ytmusic::rename_playlist(&app2, &rid, &name).await
        });
    }
}

/// Silmeden ÖNCE çağır (kaynak bilgisi lazım). Sadece kendi oluşturduğun listeler silinir.
pub fn deleting(app: &Arc<App>, pid: &str) {
    let (kind, rid) = match target(app, pid) {
        Some(t) => t,
        None => return,
    };
    if rid == "LM" {
        return;
    }
    if kind == "sc" {
        sc_lists_local_only(app);
    } else {
        let app2 = app.clone();
        spawn_err(app, "liste silme", async move {
            crate::ytmusic::delete_playlist(&app2, &rid).await
        });
    }
}
