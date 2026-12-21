// İndirme kuyruğu (Kotlin Downloads): Range ile parça parça indirir, .part devam eder,
// kapağı yanına kaydeder. Her iş bir tokio görevi olarak çalışır.
use crate::ctx::App;
use crate::library::Song;
use crate::net;
use crate::thumbs::{fix_thumb, is_square, video_thumb};
use crate::util::{move_over, now_ms};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct Job {
    pub id: String,
    pub title: String,
    pub state: String, // wait | run | done | error
    pub progress: f64,
    pub error: Option<String>,
}

pub struct Downloads {
    #[cfg(not(target_os = "android"))]
    slots: tokio::sync::Semaphore,
    pub jobs: Mutex<Vec<Job>>,
    pub rev: AtomicI64,
}

impl Downloads {
    pub fn new() -> Self {
        Downloads {
            #[cfg(not(target_os = "android"))]
            slots: tokio::sync::Semaphore::new(3),
            jobs: Mutex::new(Vec::new()),
            rev: AtomicI64::new(0),
        }
    }
    pub fn rev(&self) -> i64 {
        self.rev.load(Ordering::SeqCst)
    }
    pub fn active(&self) -> usize {
        self.jobs
            .lock()
            .unwrap()
            .iter()
            .filter(|j| j.state == "wait" || j.state == "run")
            .count()
    }
    pub fn json(&self) -> Value {
        let v: Vec<Value> = self
            .jobs
            .lock()
            .unwrap()
            .iter()
            .rev()
            .map(|j| {
                json!({
                    "id": j.id, "title": j.title, "state": j.state, "progress": j.progress,
                    "error": j.error,
                })
            })
            .collect();
        Value::Array(v)
    }
    pub fn cancel_all(&self) {
        let mut jobs = self.jobs.lock().unwrap();
        for j in jobs.iter_mut() {
            if j.state == "wait" || j.state == "run" {
                j.state = "error".into();
                j.error = Some("iptal".into());
            }
        }
        drop(jobs);
        self.rev.fetch_add(1, Ordering::SeqCst);
    }
    pub fn clear_finished(&self) {
        let mut jobs = self.jobs.lock().unwrap();
        jobs.retain(|j| j.state != "done" && j.state != "error");
        drop(jobs);
        self.rev.fetch_add(1, Ordering::SeqCst);
    }
}

impl Default for Downloads {
    fn default() -> Self {
        Self::new()
    }
}

/// İndirmeyi kuyruğa al; indirilebilir (uzak + çevrimdışı olmayan) şarkı sayısını döner.
pub fn enqueue(app: &Arc<App>, ids: Vec<String>) -> usize {
    let mut n = 0;
    for id in ids {
        let s = match app.library.get(&id) {
            Some(s) => s,
            None => continue,
        };
        if !s.is_remote() || s.offline() {
            continue;
        }
        let job = Job {
            id: id.clone(),
            title: s.title.clone(),
            state: "wait".into(),
            progress: 0.0,
            error: None,
        };
        {
            let mut jobs = app.downloads.jobs.lock().unwrap();
            // Reserve the id under the same lock as the duplicate check.
            if jobs.iter().any(|j| j.id == id && matches!(j.state.as_str(), "wait" | "run")) {
                continue;
            }
            jobs.retain(|j| j.id != id);
            jobs.push(job);
        }
        n += 1;
        let app2 = app.clone();
        tokio::spawn(async move { run(app2, id).await });
    }
    if n > 0 {
        app.downloads.rev.fetch_add(1, Ordering::SeqCst);
    }
    n
}

fn set_state(app: &App, id: &str, state: &str, progress: f64, error: Option<String>) {
    {
        let mut jobs = app.downloads.jobs.lock().unwrap();
        if let Some(j) = jobs.iter_mut().find(|j| j.id == id) {
            j.state = state.to_string();
            j.progress = progress;
            j.error = error;
        }
    }
    app.downloads.rev.fetch_add(1, Ordering::SeqCst);
}

async fn run(app: Arc<App>, id: String) {
    #[cfg(not(target_os = "android"))]
    let Ok(_slot) = app.downloads.slots.acquire().await else { return };
    {
        let mut jobs = app.downloads.jobs.lock().unwrap();
        let Some(job) = jobs.iter_mut().find(|j| j.id == id && j.state == "wait") else { return };
        job.state = "run".into();
    }
    app.downloads.rev.fetch_add(1, Ordering::SeqCst);
    let result = do_run(&app, &id).await;
    match result {
        Ok(()) => set_state(&app, &id, "done", 1.0, None),
        Err(e) => {
            let title = app
                .library
                .get(&id)
                .map(|s| s.title)
                .unwrap_or_else(|| id.clone());
            app.log.add("ERR", &format!("{title} indirilemedi: {e}"));
            set_state(&app, &id, "error", 0.0, Some(e));
        }
    }
}

async fn do_run(app: &Arc<App>, id: &str) -> Result<(), String> {
    let s = app.library.get(id).ok_or("şarkı yok")?;
    if app.prefs.get("dlWifiOnly") == "true" && !net::unmetered() {
        return Err("Wi-Fi bekleniyor".into());
    }
    let base = file_base(&s);
    let high = app.prefs.high();
    // Yüksek kalitede YouTube en iyi sesi (genelde Opus/webm), düşükte 128k AAC (m4a) verir.
    let yt_ext = if high { "webm" } else { "m4a" };
    let (url, suffix, hls): (String, String, bool) = if s.is_sc() {
        match crate::sc::stream(app, &s.sc_id()).await {
            Ok(st) => (st.url, "m4a".into(), st.hls),
            Err(_) => {
                let vid = crate::sc::video_for(app, Some(&s)).await?;
                yt_dl_stream(&vid, high, yt_ext).await?
            }
        }
    } else {
        yt_dl_stream(&s.video_id(), high, yt_ext).await?
    };
    let music_dir = app.library.music_dir.lock().unwrap().clone();
    let dest = music_dir.join(format!("{base}.{suffix}"));
    let part = music_dir.join(format!("{base}.{suffix}.part"));
    if hls {
        // Sağlayıcı yalnızca HLS veriyor: segmentleri tek dosyada birleştir.
        let mut progress = |p: f64| set_state(app, id, "run", p, None);
        crate::hls::concat(&url, &part, &mut progress).await?;
    } else {
        fetch(app, &url, &part, id).await?;
    }
    if std::fs::metadata(&part).map_or(true, |meta| meta.len() == 0) {
        return Err("indirilen dosya boş".into());
    }
    if !move_over(&part, &dest) {
        return Err("dosya taşınamadı".into());
    }
    save_art(app, &s).await;
    app.library
        .set_file(id, Some(dest.to_string_lossy().as_ref()));
    let kb = std::fs::metadata(&dest)
        .map(|m| m.len() / 1024)
        .unwrap_or(0);
    app.log
        .add("DL", &format!("{} ▸ indirildi ({kb} KB)", s.title));
    Ok(())
}

async fn fetch(app: &Arc<App>, url: &str, part: &Path, job_id: &str) -> Result<(), String> {
    const CHUNK: u64 = 1 << 20;
    if let Some(parent) = part.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut pos: u64 = std::fs::metadata(part).map(|m| m.len()).unwrap_or(0);
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .open(part)
        .map_err(|e| e.to_string())?;
    use std::io::{Seek, SeekFrom, Write};
    let mut total: i64 = -1;
    loop {
        if total >= 0 && pos as i64 >= total {
            break;
        }
        let end = pos + CHUNK - 1;
        let resp = net::client()
            .get(url)
            .header("User-Agent", net::UA)
            .header("Range", format!("bytes={pos}-{end}"))
            .header("Origin", "https://www.youtube.com")
            .header("Referer", "https://www.youtube.com/")
            .send()
            .await
            .map_err(|e| format!("HTTP: {e}"))?;
        let code = resp.status().as_u16();
        if code == 416 {
            let range = resp.headers().get("content-range").and_then(|v| v.to_str().ok());
            if complete_range(pos, range) { break; }
            return Err("HTTP 416: kısmi dosyanın boyutu doğrulanamadı".into());
        }
        if code != 206 && code != 200 {
            return Err(format!("HTTP {code}"));
        }
        if code == 200 && pos > 0 {
            file.set_len(0).map_err(|e| e.to_string())?;
            file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
            pos = 0;
        }
        let cr = resp
            .headers()
            .get("content-range")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.rsplit('/').next())
            .and_then(|s| s.parse::<i64>().ok());
        total = cr.unwrap_or_else(|| {
            if code == 200 {
                resp.content_length().map(|l| l as i64).unwrap_or(-1)
            } else {
                total
            }
        });
        let before = pos;
        if code == 206 {
            let start = resp.headers().get("content-range")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.strip_prefix("bytes "))
                .and_then(|s| s.split_once('-'))
                .and_then(|(n, _)| n.parse::<u64>().ok());
            if start != Some(pos) {
                return Err("HTTP 206: beklenmeyen başlangıç konumu".into());
            }
        }
        let mut stream = resp;
        while let Some(chunk) = stream.chunk().await.map_err(|e| e.to_string())? {
            file.write_all(&chunk).map_err(|e| e.to_string())?;
            pos += chunk.len() as u64;
            if total > 0 {
                set_state(app, job_id, "run", pos as f64 / total as f64, None);
            }
        }
        if pos == before || (total >= 0 && pos > total as u64) {
            return Err("eksik veya geçersiz veri aralığı".into());
        }
        if code == 200 {
            if total >= 0 && pos != total as u64 { return Err("indirme yarım kaldı".into()); }
            break;
        }
    }
    file.flush().map_err(|e| e.to_string())?;
    Ok(())
}

fn complete_range(pos: u64, range: Option<&str>) -> bool {
    pos > 0 && range.and_then(|s| s.strip_prefix("bytes */"))
        .and_then(|n| n.parse::<u64>().ok()) == Some(pos)
}

#[test]
fn range_error_only_finishes_a_matching_nonempty_file() {
    assert!(complete_range(42, Some("bytes */42")));
    assert!(!complete_range(42, None));
    assert!(!complete_range(42, Some("bytes */12")));
    assert!(!complete_range(0, Some("bytes */0")));
}

fn clean(t: &str) -> String {
    let re = regex_lite::Regex::new(r#"[\\/:*?"<>|\x00-\x1f]"#).unwrap();
    let ws = regex_lite::Regex::new(r"\s+").unwrap();
    ws.replace_all(&re.replace_all(t, " "), " ")
        .trim()
        .trim_end_matches('.')
        .to_string()
}

fn file_base(s: &Song) -> String {
    let name = [clean(&s.artist), clean(&s.title)]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" - ");
    let name: String = name.chars().take(150).collect();
    let key = if s.is_sc() {
        format!("sc{}", s.sc_id())
    } else {
        s.video_id()
    };
    if name.is_empty() {
        key
    } else {
        format!("{name} [{key}]")
    }
}

/// Kapağı indirilen şarkının yanına kaydet.
pub async fn save_art(app: &App, s: &Song) {
    let f = app.library.art_file(&s.id);
    if f.exists() && std::fs::metadata(&f).map(|m| m.len()).unwrap_or(0) > 0 {
        return;
    }
    let urls: Vec<String> = if !s.is_yt() {
        if s.thumb.is_empty() {
            return;
        }
        vec![s.thumb.clone()]
    } else {
        let mut v = Vec::new();
        if is_square(&s.thumb) {
            v.push(s.thumb.clone());
        }
        v.push(format!("https://i.ytimg.com/vi/{}/hq720.jpg", s.video_id()));
        v.push(fix_thumb(&s.thumb));
        v.push(video_thumb(&s.video_id()));
        v.into_iter().filter(|u| !u.is_empty()).collect()
    };
    for u in urls {
        if let Ok(resp) = net::client()
            .get(&u)
            .header("User-Agent", net::UA)
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(bytes) = resp.bytes().await {
                    if !bytes.is_empty() {
                        if let Some(parent) = f.parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        let _ = std::fs::write(&f, &bytes);
                        return;
                    }
                }
            }
        }
    }
    let _ = now_ms();
}

async fn yt_dl_stream(vid: &str, high: bool, yt_ext: &str) -> Result<(String, String, bool), String> {
    #[cfg(target_os = "android")]
    {
        let _ = (high, yt_ext);
        let vid = vid.to_string();
        let u = tokio::task::spawn_blocking(move || crate::mobile::resolve_yt(&vid))
            .await
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "YouTube akışı çözülemedi".to_string())?;
        let ext = if u.contains("mime=audio%2Fwebm") || u.contains("mime=audio/webm") {
            "webm"
        } else {
            "m4a"
        };
        return Ok((u, ext.into(), false));
    }
    #[cfg(not(target_os = "android"))]
    {
        Ok((
            crate::ytmusic::audio_url(vid, high).await?,
            yt_ext.into(),
            false,
        ))
    }
}
