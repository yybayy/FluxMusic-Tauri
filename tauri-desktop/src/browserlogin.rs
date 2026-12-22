// Hesaplara giriş (Kotlin Desktop.BrowserLogin). Giriş sayfası varsayılan tarayıcıda açılır;
// Firefox ailesinde çerez dosyasından, Chromium'da DevTools üzerinden okunur. Şifre uygulamaya gelmez.
use crate::ctx::App;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::Mutex;

#[derive(Clone)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    pub domain: String,
}

static BUSY: Mutex<Option<String>> = Mutex::new(None);
static CANCELLED: AtomicBool = AtomicBool::new(false);

pub fn cancel() {
    CANCELLED.store(true, Ordering::SeqCst);
}

fn busy_state() -> Option<String> {
    BUSY.lock().unwrap().clone()
}

const YT_HOSTS: [&str; 2] = ["youtube.com", "music.youtube.com"];

// ---- tarayıcı bulma ----

fn firefox_family() -> regex_lite::Regex {
    regex_lite::Regex::new("(?i)firefox|zen|librewolf|floorp|waterfox|mullvad|icecat|iceweasel")
        .unwrap()
}

fn windows_chromes() -> Vec<PathBuf> {
    let roots: Vec<String> = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .collect();
    let rel = [
        "Microsoft/Edge/Application/msedge.exe",
        "Google/Chrome/Application/chrome.exe",
        "BraveSoftware/Brave-Browser/Application/brave.exe",
        "Vivaldi/Application/vivaldi.exe",
        "Chromium/Application/chrome.exe",
        "Thorium/Application/thorium.exe",
    ];
    let mut out = Vec::new();
    for r in rel {
        for root in &roots {
            let p = PathBuf::from(root).join(r.replace('/', std::path::MAIN_SEPARATOR_STR));
            if p.is_file() {
                out.push(p);
            }
        }
    }
    out
}

fn browser() -> Option<String> {
    if let Ok(b) = std::env::var("FLUX_BROWSER") {
        if !b.is_empty() {
            return Some(b);
        }
    }
    if crate::desktop::windows() {
        windows_chromes()
            .first()
            .map(|p| p.to_string_lossy().to_string())
    } else {
        let chromes = [
            "chromium",
            "chromium-browser",
            "google-chrome-stable",
            "google-chrome",
            "brave",
            "brave-browser",
            "microsoft-edge-stable",
            "vivaldi-stable",
            "thorium-browser",
        ];
        chromes
            .iter()
            .find_map(|c| crate::desktop::which(c).map(|p| p.to_string_lossy().to_string()))
    }
}

fn default_browser() -> String {
    let out = if crate::desktop::windows() {
        run_capture(
            "reg",
            &[
                "query",
                "HKCU\\Software\\Microsoft\\Windows\\Shell\\Associations\\UrlAssociations\\https\\UserChoice",
                "/v",
                "ProgId",
            ],
        )
        .map(|s| {
            regex_lite::Regex::new("ProgId\\s+REG_SZ\\s+(\\S+)")
                .ok()
                .and_then(|re| re.find(&s).map(|m| m.as_str().split_whitespace().last().unwrap_or("").to_string()))
                .unwrap_or_default()
        })
        .unwrap_or_default()
    } else {
        run_capture("xdg-settings", &["get", "default-web-browser"]).unwrap_or_default()
    };
    out.trim().to_string()
}

fn run_capture(cmd: &str, args: &[&str]) -> Option<String> {
    let mut c = std::process::Command::new(cmd);
    c.args(args);
    crate::util::hide_console(&mut c);
    let out = c.output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

// ---- Firefox ailesi ----

fn firefox_roots() -> Vec<PathBuf> {
    let home = dirs::home_dir().unwrap_or_default();
    let cfg = std::env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| home.join(".config"));
    let appdata = std::env::var("APPDATA")
        .ok()
        .filter(|_| crate::desktop::windows())
        .map(PathBuf::from);
    if let Some(a) = appdata {
        vec![
            a.join("zen"),
            a.join("Mozilla/Firefox"),
            a.join("librewolf"),
            a.join("Floorp"),
            a.join("Waterfox"),
            a.join("Mullvad/MullvadBrowser"),
        ]
    } else {
        vec![
            cfg.join("zen"),
            home.join(".zen"),
            cfg.join("mozilla/firefox"),
            home.join(".mozilla/firefox"),
            cfg.join("librewolf"),
            home.join(".librewolf"),
            cfg.join("floorp"),
            home.join(".floorp"),
            home.join(".waterfox"),
            home.join("snap/firefox/common/.mozilla/firefox"),
        ]
    }
}

fn walk_dbs(root: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth == 0 {
        return;
    }
    let entries = match std::fs::read_dir(root) {
        Ok(e) => e,
        Err(_) => return,
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk_dbs(&p, depth - 1, out);
        } else if p
            .file_name()
            .map(|n| n == "cookies.sqlite")
            .unwrap_or(false)
        {
            out.push(p);
        }
    }
}

fn firefox_dbs(def: &str) -> Vec<PathBuf> {
    let roots: Vec<PathBuf> = firefox_roots().into_iter().filter(|r| r.is_dir()).collect();
    let mut dbs: Vec<PathBuf> = Vec::new();
    for r in &roots {
        walk_dbs(r, 4, &mut dbs);
    }
    dbs.sort();
    dbs.dedup();
    let keys = [
        "zen",
        "librewolf",
        "floorp",
        "waterfox",
        "mullvad",
        "firefox",
    ];
    let def_key = keys
        .iter()
        .find(|k| def.to_lowercase().contains(*k))
        .copied();
    dbs.sort_by_key(|db| {
        let dir = db
            .parent()
            .map(|p| p.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let root_hit = if def_key.map(|k| dir.contains(k)).unwrap_or(false) {
            0
        } else {
            1
        };
        let mt = std::fs::metadata(db)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        (root_hit, -mt)
    });
    dbs
}

fn use_firefox(def: &str) -> bool {
    if firefox_dbs(def).is_empty() {
        return false;
    }
    firefox_family().is_match(def) || browser().is_none()
}

fn firefox_name(def: &str) -> String {
    let n = def.trim_end_matches(".desktop");
    if !crate::desktop::windows() && firefox_family().is_match(n) {
        return n.to_string();
    }
    if let Some(m) = firefox_family().find(def) {
        return m.as_str().to_lowercase();
    }
    let root = firefox_dbs(def)
        .first()
        .map(|p| p.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    for k in ["zen", "librewolf", "floorp", "waterfox", "firefox"] {
        if root.contains(k) {
            return k.to_string();
        }
    }
    "tarayıcı".into()
}

/// cookies.sqlite kopyasından istenen sitelerin çerezleri (kapsayıcıya göre gruplu).
fn read_firefox(db: &Path, hosts: &[&str]) -> Vec<Vec<Cookie>> {
    let tmp = std::env::temp_dir().join(format!("flux-ck-{}", rand::random::<u32>()));
    let _ = std::fs::create_dir_all(&tmp);
    let copy = tmp.join("c.sqlite");
    if std::fs::copy(db, &copy).is_err() {
        let _ = std::fs::remove_dir_all(&tmp);
        return Vec::new();
    }
    let wal = PathBuf::from(format!("{}-wal", db.to_string_lossy()));
    if wal.is_file() {
        let _ = std::fs::copy(&wal, tmp.join("c.sqlite-wal"));
    }
    let mut groups: Vec<(String, Vec<Cookie>)> = Vec::new();
    if let Ok(conn) = rusqlite::Connection::open(&copy) {
        let mut sql =
            String::from("SELECT name, value, host, originAttributes FROM moz_cookies WHERE ");
        let clauses: Vec<String> = hosts
            .iter()
            .map(|_| "host = ? OR host = ?".to_string())
            .collect();
        sql.push_str(&clauses.join(" OR "));
        sql.push_str(" ORDER BY lastAccessed");
        let mut params: Vec<String> = Vec::new();
        for h in hosts {
            params.push((*h).to_string());
            params.push(format!(".{h}"));
        }
        if let Ok(mut stmt) = conn.prepare(&sql) {
            let rows = stmt.query_map(rusqlite::params_from_iter(params.iter()), |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3).unwrap_or_default(),
                ))
            });
            if let Ok(rows) = rows {
                for row in rows.flatten() {
                    let (name, value, host, oa) = row;
                    if oa.contains("privateBrowsingId") || oa.contains("partitionKey") {
                        continue;
                    }
                    match groups.iter_mut().find(|(k, _)| *k == oa) {
                        Some((_, v)) => v.push(Cookie {
                            name,
                            value,
                            domain: host,
                        }),
                        None => groups.push((
                            oa,
                            vec![Cookie {
                                name,
                                value,
                                domain: host,
                            }],
                        )),
                    }
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
    groups.sort_by_key(|(k, _)| if k.is_empty() { 0 } else { 1 });
    groups.into_iter().map(|(_, v)| v).collect()
}

/// Çerezlerden YouTube oturum çerezi (SAPISID yoksa null).
fn yt_cookie(cookies: &[Cookie]) -> Option<String> {
    let yt: Vec<&Cookie> = cookies
        .iter()
        .filter(|c| {
            let d = c.domain.trim_start_matches('.');
            d == "youtube.com" || d == "music.youtube.com"
        })
        .collect();
    let has_sapisid = yt
        .iter()
        .any(|c| (c.name == "SAPISID" || c.name == "__Secure-3PAPISID") && !c.value.is_empty());
    if !has_sapisid {
        return None;
    }
    let mut sorted = yt.clone();
    sorted.sort_by_key(|c| c.domain.len());
    let mut order: Vec<String> = Vec::new();
    let mut map: HashMap<String, String> = HashMap::new();
    for c in sorted {
        if !map.contains_key(&c.name) {
            order.push(c.name.clone());
        }
        map.insert(c.name.clone(), c.value.clone());
    }
    Some(
        order
            .iter()
            .map(|n| format!("{n}={}", map.get(n).cloned().unwrap_or_default()))
            .collect::<Vec<_>>()
            .join("; "),
    )
}

// ---- Chrome DevTools Protocol ----

struct Cdp {
    out: tokio::sync::mpsc::UnboundedSender<Value>,
    inp: tokio::sync::Mutex<tokio::sync::mpsc::UnboundedReceiver<Value>>,
    next: AtomicI64,
}

impl Cdp {
    async fn connect(url: &str) -> Option<Cdp> {
        let (ws, _) = tokio_tungstenite::connect_async(url).await.ok()?;
        let (mut write, mut read) = ws.split();
        let (out_tx, mut out_rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
        let (in_tx, in_rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
        tokio::spawn(async move {
            while let Some(v) = out_rx.recv().await {
                let s = serde_json::to_string(&v).unwrap_or_default();
                if write
                    .send(tokio_tungstenite::tungstenite::Message::Text(s))
                    .await
                    .is_err()
                {
                    break;
                }
            }
        });
        tokio::spawn(async move {
            while let Some(msg) = read.next().await {
                if let Ok(tokio_tungstenite::tungstenite::Message::Text(t)) = msg {
                    if let Ok(v) = serde_json::from_str::<Value>(&t) {
                        let _ = in_tx.send(v);
                    }
                }
            }
        });
        Some(Cdp {
            out: out_tx,
            inp: tokio::sync::Mutex::new(in_rx),
            next: AtomicI64::new(0),
        })
    }

    async fn call(&self, method: &str, params: Value) -> Option<Value> {
        let id = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        self.out
            .send(json!({"id": id, "method": method, "params": params}))
            .ok()?;
        let mut rx = self.inp.lock().await;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let remain = deadline.saturating_duration_since(std::time::Instant::now());
            if remain.is_zero() {
                return None;
            }
            let v = tokio::time::timeout(remain, rx.recv()).await.ok()??;
            if v.get("id").and_then(|x| x.as_i64()) == Some(id) {
                if v.get("error").is_some() {
                    return None;
                }
                return Some(v.get("result").cloned().unwrap_or_else(|| json!({})));
            }
        }
    }
}

fn cookies_from_result(r: &Value) -> Vec<Cookie> {
    let arr = r
        .get("cookies")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    arr.iter()
        .filter(|it| it.get("partitionKey").map(|p| p.is_null()).unwrap_or(true))
        .map(|it| Cookie {
            name: it
                .get("name")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            value: it
                .get("value")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            domain: it
                .get("domain")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
        })
        .collect()
}

async fn devtools_port(
    profile: &Path,
    timeout_secs: u64,
    child_alive: &mut tokio::process::Child,
) -> Option<(String, String)> {
    let port_file = profile.join("DevToolsActivePort");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(timeout_secs);
    loop {
        if let Ok(t) = std::fs::read_to_string(&port_file) {
            let lines: Vec<String> = t.lines().map(|s| s.trim().to_string()).collect();
            if lines.len() >= 2 {
                return Some((lines[0].clone(), lines[1].clone()));
            }
        }
        match child_alive.try_wait() {
            Ok(Some(_)) => return None,
            _ => {}
        }
        if std::time::Instant::now() > deadline {
            return None;
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
}

fn chrome_cmd(exe: &str, profile: &Path, url: &str, headless: bool) -> tokio::process::Command {
    let mut c = tokio::process::Command::new(exe);
    c.arg(format!("--user-data-dir={}", profile.display()));
    c.arg("--remote-debugging-port=0");
    if headless {
        c.arg("--headless=new");
    }
    c.arg("--remote-allow-origins=http://127.0.0.1");
    c.arg("--no-first-run");
    c.arg("--no-default-browser-check");
    c.arg("--disable-features=Translate");
    if headless {
        c.arg("--window-size=520,760");
    } else {
        c.arg("--window-size=520,760");
        c.arg(format!("--app={url}"));
    }
    c.arg(url);
    c.stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    crate::util::hide_console_tokio(&mut c);
    c
}

/// Giriş penceresi açmadan tarayıcının güncel çerezlerinden YouTube oturumunu çıkar.
async fn peek_yt(app: &App) -> Option<String> {
    let def = default_browser();
    if use_firefox(&def) {
        let mut invalid: Vec<String> = Vec::new();
        for db in firefox_dbs(&def) {
            for group in read_firefox(&db, &YT_HOSTS) {
                let c = match yt_cookie(&group) {
                    Some(c) => c,
                    None => continue,
                };
                if invalid.contains(&c) {
                    continue;
                }
                match crate::ytmusic::check_cookie(app, &c).await {
                    "valid" => return Some(c),
                    "invalid" => invalid.push(c),
                    _ => {}
                }
            }
        }
        return None;
    }
    let exe = browser()?;
    let profile = app.data_dir.join("browser-youtube");
    if !profile.is_dir() {
        return None;
    }
    let _ = std::fs::remove_file(profile.join("DevToolsActivePort"));
    let mut child = chrome_cmd(&exe, &profile, "https://music.youtube.com/", true)
        .spawn()
        .ok()?;
    let result = async {
        let (port, path) = devtools_port(&profile, 15, &mut child).await?;
        let cdp = Cdp::connect(&format!("ws://127.0.0.1:{port}{path}")).await?;
        tokio::time::sleep(std::time::Duration::from_secs(6)).await;
        let r = cdp.call("Storage.getCookies", json!({})).await?;
        let _ = cdp.call("Browser.close", json!({})).await;
        let cookies = cookies_from_result(&r);
        let c = yt_cookie(&cookies)?;
        Some(c)
    }
    .await;
    let _ = child.kill().await;
    result
}

async fn run_yt(app: &App, url: &str) -> Option<String> {
    if busy_state().is_some() {
        return None;
    }
    *BUSY.lock().unwrap() = Some("youtube".into());
    CANCELLED.store(false, Ordering::SeqCst);
    let out = run_yt_inner(app, url).await;
    *BUSY.lock().unwrap() = None;
    out
}

async fn run_yt_inner(app: &App, url: &str) -> Option<String> {
    let def = default_browser();
    if use_firefox(&def) {
        crate::desktop::open_url(url).await;
        app.log.add(
            "SYS",
            &format!(
                "youtube girişi: {} tarayıcısında açıldı",
                firefox_name(&def)
            ),
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15 * 60);
        let mut invalid: Vec<String> = Vec::new();
        while !CANCELLED.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
            for db in firefox_dbs(&def) {
                for group in read_firefox(&db, &YT_HOSTS) {
                    let c = match yt_cookie(&group) {
                        Some(c) => c,
                        None => continue,
                    };
                    if invalid.contains(&c) {
                        continue;
                    }
                    match crate::ytmusic::check_cookie(app, &c).await {
                        "valid" => return Some(c),
                        "invalid" => invalid.push(c),
                        _ => {}
                    }
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        }
        return None;
    }
    run_chrome_window(app, "youtube", url, true).await
}

async fn run_sc(app: &App, url: &str) -> Option<String> {
    if busy_state().is_some() {
        return None;
    }
    *BUSY.lock().unwrap() = Some("soundcloud".into());
    CANCELLED.store(false, Ordering::SeqCst);
    let out = async {
        let def = default_browser();
        if use_firefox(&def) {
            crate::desktop::open_url(url).await;
            app.log.add(
                "SYS",
                &format!(
                    "soundcloud girişi: {} tarayıcısında açıldı",
                    firefox_name(&def)
                ),
            );
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15 * 60);
            while !CANCELLED.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
                for db in firefox_dbs(&def) {
                    for group in read_firefox(&db, &["soundcloud.com"]) {
                        if let Some(t) = sc_token(&group) {
                            return Some(t);
                        }
                    }
                }
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
            None
        } else {
            run_chrome_window(app, "soundcloud", url, false).await
        }
    }
    .await;
    *BUSY.lock().unwrap() = None;
    out
}

fn sc_token(cookies: &[Cookie]) -> Option<String> {
    cookies
        .iter()
        .find(|c| {
            c.name == "oauth_token" && c.domain.ends_with("soundcloud.com") && !c.value.is_empty()
        })
        .map(|c| c.value.clone())
}

async fn run_chrome_window(app: &App, service: &str, url: &str, youtube: bool) -> Option<String> {
    let exe = browser()?;
    let profile = app.data_dir.join(format!("browser-{service}"));
    let _ = std::fs::create_dir_all(&profile);
    let _ = std::fs::remove_file(profile.join("DevToolsActivePort"));
    let mut child = chrome_cmd(&exe, &profile, url, false).spawn().ok()?;
    let name = Path::new(&exe)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    app.log
        .add("SYS", &format!("{service} girişi: {name} penceresi açıldı"));
    let result = async {
        let (port, path) = devtools_port(&profile, 20, &mut child).await?;
        let cdp = Cdp::connect(&format!("ws://127.0.0.1:{port}{path}")).await?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15 * 60);
        let mut invalid: Vec<String> = Vec::new();
        loop {
            if CANCELLED.load(Ordering::SeqCst) || std::time::Instant::now() > deadline {
                return None;
            }
            match child.try_wait() {
                Ok(Some(_)) => return None,
                _ => {}
            }
            tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
            let r = match cdp.call("Storage.getCookies", json!({})).await {
                Some(r) => r,
                None => continue,
            };
            let cookies = cookies_from_result(&r);
            if youtube {
                if let Some(c) = yt_cookie(&cookies) {
                    if !invalid.contains(&c) {
                        match crate::ytmusic::check_cookie(app, &c).await {
                            "valid" => {
                                let _ = cdp.call("Browser.close", json!({})).await;
                                return Some(c);
                            }
                            "invalid" => invalid.push(c),
                            _ => {}
                        }
                    }
                }
            } else if let Some(t) = sc_token(&cookies) {
                let _ = cdp.call("Browser.close", json!({})).await;
                return Some(t);
            }
        }
    }
    .await;
    let _ = child.kill().await;
    result
}

// ---- dışa açık API ----

#[cfg(not(target_os = "android"))]
fn automatic_probe<T>(custom_data: bool, permission: &str, probe: impl FnOnce() -> T) -> Option<T> {
    (!custom_data && permission == "true").then(probe)
}

pub async fn fresh_yt_cookie(app: &App) -> Option<String> {
    #[cfg(not(target_os = "android"))]
    let probe = automatic_probe(
        crate::arg("--data").is_some(),
        &app.prefs.get("browserAutoLogin"),
        || peek_yt(app),
    )?;
    #[cfg(target_os = "android")]
    let probe = peek_yt(app);
    probe.await
}

#[cfg(all(test, not(target_os = "android")))]
#[test]
fn automatic_login_requires_consent_and_normal_profile() {
    let mut calls = 0;
    for (custom, permission, expected) in [
        (false, "", 0),
        (false, "false", 0),
        (false, "yes", 0),
        (true, "true", 0),
        (false, "true", 1),
        (false, "false", 1),
    ] {
        automatic_probe(custom, permission, || calls += 1);
        assert_eq!(calls, expected);
    }
}

/// Girişi aç, kullanıcı oturum açınca YouTube çerezini doğrula ve kaydet.
pub async fn login_youtube(app: &App) -> bool {
    let url = "https://accounts.google.com/ServiceLogin?ltmpl=music&service=youtube&passive=true\
&continue=https%3A%2F%2Fwww.youtube.com%2Fsignin%3Faction_handle_signin%3Dtrue%26next%3Dhttps%253A%252F%252Fmusic.youtube.com%252F";
    let cookie = match run_yt(app, url).await {
        Some(c) => c,
        None => return false,
    };
    match crate::ytmusic::login(app, &cookie).await {
        Ok(_) => true,
        Err(_) => {
            app.log.add(
                "ERR",
                "YouTube profile verification failed; session was not stored",
            );
            false
        }
    }
}

/// SoundCloud girişi: oauth_token çerezini yakala ve kaydet.
pub async fn login_soundcloud(app: &App) -> bool {
    match run_sc(app, "https://soundcloud.com/signin").await {
        Some(t) => {
            app.sc.save_token(app, &t);
            true
        }
        None => false,
    }
}

/// Çıkışta o servisin tarayıcı profilini sil.
pub fn forget(app: &App, service: &str) {
    let _ = std::fs::remove_dir_all(app.data_dir.join(format!("browser-{service}")));
}
