// Medya çözümleme: YouTube/SoundCloud adreslerini ve arama sonuçlarını yt-dlp ile al.
// NewPipeExtractor (Java) yerine yt-dlp (tek başına binary, JVM gerektirmez).
use crate::util::now_ms;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::OnceLock;
use tokio::process::Command;

static YTDLP: OnceLock<Option<PathBuf>> = OnceLock::new();

/// yt-dlp yolunu bul: FLUX_YTDLP → uygulama klasörü → PATH.
pub fn tool() -> Option<PathBuf> {
    YTDLP
        .get_or_init(|| {
            if let Ok(p) = std::env::var("FLUX_YTDLP") {
                if !p.is_empty() && PathBuf::from(&p).is_file() {
                    return Some(PathBuf::from(p));
                }
            }
            if let Ok(exe) = std::env::current_exe() {
                if let Some(dir) = exe.parent() {
                    let name = if cfg!(windows) {
                        "yt-dlp.exe"
                    } else {
                        "yt-dlp"
                    };
                    for cand in [dir.join(name), dir.join("bin").join(name)] {
                        if cand.is_file() {
                            return Some(cand);
                        }
                    }
                }
            }
            which("yt-dlp")
        })
        .clone()
}

fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let exts: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.CMD;.BAT".into())
            .split(';')
            .map(|s| s.to_lowercase())
            .collect()
    } else {
        vec![String::new()]
    };
    for dir in std::env::split_paths(&path) {
        for ext in &exts {
            let f = dir.join(format!("{name}{ext}"));
            if f.is_file() {
                return Some(f);
            }
        }
    }
    None
}

pub fn available() -> bool {
    tool().is_some()
}

/// Arama/oynatma listesi girdisi (arayüz Song biçimine yakın).
#[derive(Clone)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub dur: i64,
    pub thumb: String,
    pub url: String,
}

fn entry_from(v: &Value) -> Option<Entry> {
    let id = v.get("id").and_then(|x| x.as_str())?.to_string();
    let title = v
        .get("title")
        .and_then(|x| x.as_str())
        .unwrap_or("?")
        .to_string();
    let artist = v
        .get("artist")
        .or_else(|| v.get("uploader"))
        .or_else(|| v.get("channel"))
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    // Android köprüsü süreyi "dur" adıyla yazar; masaüstü "duration" kullanır.
    // İkisi de okunmazsa süre 0 kalıyor ve yedek video seçimi yanlış puanlanıyordu.
    let dur = v
        .get("duration")
        .or_else(|| v.get("dur"))
        .and_then(|x| x.as_f64())
        .unwrap_or(0.0) as i64;
    let thumb = v
        .get("thumbnail")
        .and_then(|x| x.as_str())
        .map(|s| s.to_string())
        .or_else(|| {
            v.get("thumbnails")
                .and_then(|x| x.as_array())
                .and_then(|a| a.last())
                .and_then(|t| t.get("url"))
                .and_then(|x| x.as_str())
                .map(|s| s.to_string())
        })
        .unwrap_or_default();
    let url = v
        .get("webpage_url")
        .or_else(|| v.get("url"))
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    Some(Entry {
        id,
        title,
        artist,
        dur,
        thumb,
        url,
    })
}

async fn run_json(args: &[String]) -> Result<Value, String> {
    let exe = tool().ok_or("yt-dlp bulunamadı")?;
    let mut c = Command::new(exe);
    c.args(args);
    crate::util::hide_console_tokio(&mut c);
    let out = c
        .output()
        .await
        .map_err(|e| format!("yt-dlp çalıştırılamadı: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("yt-dlp hata: {}", err.lines().last().unwrap_or("")));
    }
    let txt = String::from_utf8_lossy(&out.stdout);
    serde_json::from_str(&txt).map_err(|e| format!("yt-dlp JSON: {e}"))
}

/// Arama: `ytsearch`. limit kadar sonuç.
pub async fn search(query: &str, limit: usize) -> Result<Vec<Entry>, String> {
    search_with("ytsearch", query, limit).await
}

/// SoundCloud araması.
pub async fn search_sc(query: &str, limit: usize) -> Result<Vec<Entry>, String> {
    search_with("scsearch", query, limit).await
}

pub async fn search_with(prefix: &str, query: &str, limit: usize) -> Result<Vec<Entry>, String> {
    #[cfg(target_os = "android")]
    {
        let _ = limit;
        if prefix.starts_with("sc") {
            // Android'de SC araması boş döner; video_for yedeğinin
            // (parse eden) çalışması için aynı aramayı YouTube ile yap.
            if let Some(json) = crate::mobile::search_yt(query) {
                let arr: Vec<Value> = serde_json::from_str(&json).unwrap_or_default();
                return Ok(arr.iter().filter_map(entry_from).collect());
            }
            return Ok(Vec::new());
        }
        if let Some(json) = crate::mobile::search_yt(query) {
            let arr: Vec<Value> = serde_json::from_str(&json).unwrap_or_default();
            return Ok(arr.iter().filter_map(entry_from).collect());
        }
        return Err("arama başarısız".into());
    }
    #[cfg(not(target_os = "android"))]
    {
        let spec = format!("{prefix}{limit}:{query}");
        let v = run_json(&[
            spec,
            "--flat-playlist".into(),
            "-J".into(),
            "--no-warnings".into(),
            "--no-playlist".into(),
        ])
        .await?;
        Ok(collect_entries(&v))
    }
}

/// Liste ya da kanal: `--flat-playlist` JSON.
pub async fn playlist(url: &str, limit: usize) -> Result<(String, Vec<Entry>), String> {
    let v = run_json(&[
        url.to_string(),
        "--flat-playlist".into(),
        "-J".into(),
        "--no-warnings".into(),
    ])
    .await?;
    let name = v
        .get("title")
        .and_then(|x| x.as_str())
        .unwrap_or("liste")
        .to_string();
    let mut e = collect_entries(&v);
    e.truncate(limit);
    Ok((name, e))
}

fn collect_entries(v: &Value) -> Vec<Entry> {
    let mut out = Vec::new();
    if let Some(arr) = v.get("entries").and_then(|x| x.as_array()) {
        for it in arr {
            if let Some(e) = entry_from(it) {
                out.push(e);
            }
        }
    } else if let Some(e) = entry_from(v) {
        out.push(e);
    }
    out
}

/// Video içerikli YouTube parçası için görüntü + ses adresleri.
/// YouTube müzik videolarında ses ve görüntü ayrı DASH akışlarıdır: yt-dlp'den
/// `video+audio` istenir (`-g` iki satır döner). Tek dosyalı (muxed) bir akış
/// bulunabilirse ses adresi boş döner. mpv iki akışı da aynı zaman çizelgesinde
/// senkron oynatır (loadfile + audio-files-append).
pub async fn video_urls(url: &str, max_height: u32) -> Result<(String, Option<String>), String> {
    let exe = tool().ok_or("yt-dlp bulunamadı")?;
    let h = if max_height == 0 { 720 } else { max_height };
    let fmt = format!("bestvideo[height<={h}][ext=mp4][vcodec^=avc1]+bestaudio[ext=m4a]/bestvideo[height<={h}][ext=mp4]+bestaudio[ext=m4a]/bestvideo[height<={h}]+bestaudio/best[ext=mp4][vcodec!=none][acodec!=none]/best");
    let mut c = Command::new(exe);
    c.args(["-f", fmt.as_str(), "-g", "--no-warnings", "--no-playlist", url]);
    crate::util::hide_console_tokio(&mut c);
    let out = c
        .output()
        .await
        .map_err(|e| format!("yt-dlp çalıştırılamadı: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("video çözülemedi: {}", err.lines().last().unwrap_or("")));
    }
    let urls: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| l.starts_with("http"))
        .collect();
    let video = urls.first().cloned().ok_or_else(|| "video adresi boş".to_string())?;
    let audio = urls.get(1).cloned();
    Ok((video, audio))
}

/// Tek bir video/parça için ses akış adresi. `high` true ise bulunabilecek en
/// yüksek bit hızlı ses seçilir (YouTube'da genelde Opus ~160k; oturum açık
/// Premium çerezle 256k AAC). false ise az yer kaplayan ~128k AAC (m4a) tercih edilir.
pub async fn audio_url(url: &str, high: bool) -> Result<String, String> {
    let exe = tool().ok_or("yt-dlp bulunamadı")?;
    let fmt = if high {
        "bestaudio/best"
    } else {
        "bestaudio[ext=m4a]/bestaudio/best"
    };
    // node var mı? (web_embedded istemcisi için gerekli) — bir kez kontrol et.
    static HAS_NODE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let has_node = *HAS_NODE.get_or_init(|| {
        let mut c = std::process::Command::new("node");
        c.arg("--version");
        crate::util::hide_console(&mut c);
        c.output().map(|o| o.status.success()).unwrap_or(false)
    });
    if has_node {
        let mut c = Command::new(&exe);
        c.args([
            "--js-runtimes", "node",
            "--extractor-args", "youtube:player-client=web_embedded",
            "-f", fmt, "-g", "--no-warnings", "--no-playlist", url,
        ]);
        crate::util::hide_console_tokio(&mut c);
        if let Ok(out) = c.output().await {
            if out.status.success() {
                let u = String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if !u.is_empty() && !u.contains("rqh=1") {
                    return Ok(u);
                }
            }
        }
    }
    // Varsayılan yol (visionos dahil): bazı adresler rqh=1 içerebilir;
    // bunlar oynatıcıda 403 verebilir ama son çare olarak denenir.
    let mut c = Command::new(exe);
    c.args(["-f", fmt, "-g", "--no-warnings", "--no-playlist", url]);
    crate::util::hide_console_tokio(&mut c);
    let out = c
        .output()
        .await
        .map_err(|e| format!("yt-dlp çalıştırılamadı: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("çözülemedi: {}", err.lines().last().unwrap_or("")));
    }
    let url = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    if url.is_empty() {
        Err("akış adresi yok".into())
    } else {
        Ok(url)
    }
}

/// Tek parça üst verisi (SoundCloud vb.).
pub async fn track(url: &str) -> Result<Entry, String> {
    let v = run_json(&[url.to_string(), "-J".into(), "--no-warnings".into()]).await?;
    entry_from(&v).ok_or_else(|| "parça bilgisi yok".into())
}

pub fn now() -> i64 {
    now_ms()
}
