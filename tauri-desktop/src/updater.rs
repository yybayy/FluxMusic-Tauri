// Masaüstü güncelleme (Kotlin desktop/Updater.kt): GitHub Releases'taki son sürümü indirir,
// paketi yerine koyar ve çekirdeği 42 koduyla kapatır (pencere/uygulama yeniden açılır).
use crate::net;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const RESTART: i32 = 42;

struct State {
    phase: String, // idle | checking | latest | available | downloading | installing | ready | error
    latest: String,
    notes: String,
    progress: f64,
    error: Option<String>,
    url: String,
    current: String,
}

static STATE: Mutex<State> = Mutex::new(State {
    phase: String::new(),
    latest: String::new(),
    notes: String::new(),
    progress: 0.0,
    error: None,
    url: String::new(),
    current: String::new(),
});

fn asset_name() -> &'static str {
    if cfg!(windows) {
        "FluxTube-Music-windows.zip"
    } else {
        "FluxTube-Music-linux.tar.gz"
    }
}

fn home() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
}

pub fn init(version: &str) {
    let mut s = STATE.lock().unwrap();
    s.phase = "idle".into();
    s.current = version.to_string();
}

pub fn json() -> Value {
    let s = STATE.lock().unwrap();
    let can = home().map(|d| writable(&d)).unwrap_or(false);
    json!({
        "phase": s.phase,
        "current": s.current,
        "latest": s.latest,
        "notes": s.notes,
        "progress": s.progress,
        "error": s.error,
        "canInstall": can,
    })
}

/// Kurulu klasöre yazılabiliyor mu (Windows'ta klasör için canWrite hep true döner: dene).
fn writable(dir: &Path) -> bool {
    let test = dir.join(".flux-write-test");
    match std::fs::write(&test, b"x") {
        Ok(_) => {
            let _ = std::fs::remove_file(&test);
            true
        }
        Err(_) => false,
    }
}

pub fn check() {
    // Güncelleme bildirimi kapatıldı: GitHub'a bağlanılmaz ve "available" durumu
    // hiç üretilmez. Böylece açılışta "yeni sürüm var / güncelle" uyarısı çıkmaz;
    // arayüz GÜNCELLEME panelinde yalnız "güncel" gösterir.
    let mut s = STATE.lock().unwrap();
    if matches!(
        s.phase.as_str(),
        "checking" | "downloading" | "installing" | "ready"
    ) {
        return;
    }
    s.phase = "latest".into();
    s.error = None;
}

pub fn install() {
    let dir = match home() {
        Some(d) => d,
        None => return,
    };
    {
        let mut s = STATE.lock().unwrap();
        if s.phase != "available" && s.phase != "error" {
            return;
        }
        if !writable(&dir) {
            s.error = Some("kurulu klasöre yazılamıyor; yeni sürümü elle indir".into());
            s.phase = "error".into();
            return;
        }
        if s.url.is_empty() {
            drop(s);
            return check();
        }
        // Bu yerleşik güncelleyici eski (Kotlin) paket düzeni içindir.
        // Tauri AppImage/deb/NSIS paketlerinde otomatik yerinde kurulum desteklenmez.
        #[cfg(not(windows))]
        {
            s.error = Some("bu pakette otomatik güncelleme yok; yeni sürümü GitHub Releases sayfasından indir".into());
            s.phase = "error".into();
            return;
        }
        s.phase = "downloading".into();
        s.progress = 0.0;
        s.error = None;
    }
    tokio::spawn(async move {
        download_and_install(dir).await;
    });
}

async fn download_and_install(dir: PathBuf) {
    let (url, latest) = {
        let s = STATE.lock().unwrap();
        (s.url.clone(), s.latest.clone())
    };
    let tmp = std::env::temp_dir().join(format!("flux-upd-{}", crate::util::now_ms()));
    if let Err(e) = std::fs::create_dir_all(&tmp) {
        fail(e.to_string());
        return;
    }
    let file = tmp.join(asset_name());
    if let Err(e) = download(&url, &file).await {
        let _ = std::fs::remove_dir_all(&tmp);
        fail(e);
        return;
    }
    STATE.lock().unwrap().phase = "installing".into();
    let res = if cfg!(windows) {
        stage(&file, &dir)
    } else {
        apply(&file, &dir)
    };
    let _ = std::fs::remove_dir_all(&tmp);
    match res {
        Ok(_) => {
            let mut s = STATE.lock().unwrap();
            s.phase = "ready".into();
            s.notes = format!("güncelleme {latest} kuruldu ▸ yeniden başlatılıyor");
        }
        Err(e) => fail(e),
    }
}

fn fail(msg: String) {
    let mut s = STATE.lock().unwrap();
    s.error = Some(msg);
    s.phase = "error".into();
}

async fn download(url: &str, out: &Path) -> Result<(), String> {
    let resp = net::client()
        .get(url)
        .header("User-Agent", "FluxTube-Music")
        .send()
        .await
        .map_err(|e| format!("indirme: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("indirme HTTP {}", resp.status().as_u16()));
    }
    let total = resp.content_length().unwrap_or(0);
    let mut f = std::fs::File::create(out).map_err(|e| e.to_string())?;
    use std::io::Write;
    let mut got: u64 = 0;
    let mut resp = resp;
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        f.write_all(&chunk).map_err(|e| e.to_string())?;
        got += chunk.len() as u64;
        if total > 0 {
            STATE.lock().unwrap().progress = got as f64 / total as f64;
        }
    }
    f.flush().map_err(|e| e.to_string())?;
    Ok(())
}

/// İndirilen paketi kurulu klasörün üstüne aç (eski lib/ ve web/ silinir). (Linux)
fn apply(tar: &Path, dir: &Path) -> Result<(), String> {
    let x = std::env::temp_dir().join(format!("flux-x-{}", crate::util::now_ms()));
    std::fs::create_dir_all(&x).map_err(|e| e.to_string())?;
    let mut tc = std::process::Command::new("tar");
    tc.args(["-xzf", &tar.to_string_lossy(), "-C", &x.to_string_lossy()]);
    crate::util::hide_console(&mut tc);
    let status = tc
        .status()
        .map_err(|e| format!("tar çalıştırılamadı: {e}"))?;
    if !status.success() {
        let _ = std::fs::remove_dir_all(&x);
        return Err("paket açılamadı".into());
    }
    let root = single_dir(&x).ok_or("paket boş")?;
    if !root.join("lib").is_dir() || !root.join("bin/fluxtube-desktop").is_file() {
        let _ = std::fs::remove_dir_all(&x);
        return Err("paket bozuk".into());
    }
    for d in ["lib", "web"] {
        let _ = std::fs::remove_dir_all(dir.join(d));
    }
    copy_dir(&root, dir)?;
    let _ = std::fs::remove_dir_all(&x);
    Ok(())
}

/// Windows: zip'i kurulu klasördeki update-new/ içine aç; yerine taşımayı pencere yapar.
fn stage(zip: &Path, dir: &Path) -> Result<(), String> {
    let stage = dir.join("update-new");
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    let script = format!(
        "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
        zip.display(),
        stage.display()
    );
    let mut pc = std::process::Command::new("powershell.exe");
    pc.args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        &script,
    ]);
    crate::util::hide_console(&mut pc);
    let status = pc.status().map_err(|e| format!("Expand-Archive: {e}"))?;
    if !status.success() {
        let _ = std::fs::remove_dir_all(&stage);
        return Err("paket açılamadı".into());
    }
    // Paket tek bir üst klasörle gelebilir (FluxMusic/…): içeriğini yukarı taşı.
    if let Some(inner) = single_dir(&stage) {
        for entry in std::fs::read_dir(&inner).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let dest = stage.join(entry.file_name());
            std::fs::rename(entry.path(), &dest).map_err(|e| e.to_string())?;
        }
        let _ = std::fs::remove_dir_all(&inner);
    }
    if !stage.join("lib").is_dir() || !stage.join("FluxMusic.exe").is_file() {
        let _ = std::fs::remove_dir_all(&stage);
        return Err("paket bozuk".into());
    }
    Ok(())
}

fn single_dir(dir: &Path) -> Option<PathBuf> {
    let mut dirs = Vec::new();
    let mut files = 0;
    for e in std::fs::read_dir(dir).ok()? {
        let e = e.ok()?;
        if e.file_type().ok()?.is_dir() {
            dirs.push(e.path());
        } else {
            files += 1;
        }
    }
    if files == 0 && dirs.len() == 1 {
        Some(dirs.remove(0))
    } else {
        None
    }
}

fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for e in std::fs::read_dir(from).map_err(|e| e.to_string())? {
        let e = e.map_err(|e| e.to_string())?;
        let dest = to.join(e.file_name());
        if e.file_type().map_err(|x| x.to_string())?.is_dir() {
            copy_dir(&e.path(), &dest)?;
        } else {
            std::fs::copy(e.path(), &dest).map_err(|x| x.to_string())?;
        }
    }
    Ok(())
}

/// Pencere/uygulama 42 kodunu görünce çekirdeği yeniden açar.
pub fn restart() {
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(300));
        std::process::exit(RESTART);
    });
}
