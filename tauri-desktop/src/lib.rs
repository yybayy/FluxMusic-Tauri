// FluxMusic masaüstü çekirdeği (Tauri 2 + Rust).
//
// Kotlin `desktop/Main.kt`'nin karşılığı: kitaplık + YouTube/SoundCloud + mpv
// oynatıcı + arayüzü sunan yerel HTTP sunucusu. Arayüz (`app.js`) hiç
// değiştirilmez: köprü (`window.FM`) yerel sunucuya gider, mpv sesi çalar.
pub mod bridge;
pub mod browserlogin;
pub mod ctx;
#[cfg(not(target_os = "android"))]
pub mod discord_rpc;
pub mod desktop;
pub mod downloads;
pub mod extract;
pub mod hls;
pub mod history;
pub mod library;
pub mod logbook;
pub mod lyrics;
#[cfg(target_os = "android")]
pub mod mobile;
pub mod mpv;
pub mod net;
pub mod prefs;
pub mod remote;
pub mod sc;
pub mod secure_store;
pub mod store;
pub mod suggestions;
pub mod taste;
pub mod thumbs;
pub mod updater;
pub mod util;
pub mod ytmusic;

use std::future::Future;
use std::net::TcpListener as StdListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::Response;
use axum::Router;
use serde_json::Value;

// Arayüz tek kaynaktan gelir: derleme sırasında gömülür; geliştirmede disk
// klasörü varsa oradan okunur (`--web` / FLUX_WEB ile değiştirilebilir).
static EMBEDDED: include_dir::Dir<'static> = include_dir::include_dir!("$CARGO_MANIFEST_DIR/web");

// Köprü betiği gömülür (tek kaynak: fm-shim.js).
const SHIM: &str = include_str!("../fm-shim.js");

// Tüm arka plan işleri bu çalışma zamanında döner (Tauri'nin ana iş parçacığından ayrı).
// mpv/indirme/modüller `tokio::spawn` kullandığı için hepsi bu runtime üzerinde koşar.
static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

/// Arka plan görevi başlat (crate::spawn). Modüller bu yardımcıyı çağırır.
pub fn spawn<F>(f: F)
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    RT.get().expect("tokio çalışma zamanı kurulmadı").spawn(f);
}

// ---------------------------------------------------------------------------
// Yerel HTTP sunucusu (Kotlin desktop/Server.kt)
// ---------------------------------------------------------------------------

struct LocalServer {
    token: String,
    port: u16,
    #[cfg(not(target_os = "android"))]
    bridge: Arc<bridge::Bridge>,
    #[cfg(target_os = "android")]
    bridge: tokio::sync::watch::Receiver<Option<Arc<bridge::Bridge>>>,
    /// Geliştirme: arayüz klasörü diskte ise oradan; yoksa gömülü kopyadan.
    web: Option<PathBuf>,
    /// Başarısız uzak kapaklar sonsuza kadar birikmesin (LRU-512).
    no_art: Mutex<Vec<String>>,
}

impl LocalServer {
    #[cfg(not(target_os = "android"))]
    fn core(&self) -> Arc<bridge::Bridge> {
        self.bridge.clone()
    }

    #[cfg(target_os = "android")]
    fn core(&self) -> Arc<bridge::Bridge> {
        // Only reached after the request gate in handle_req.
        self.bridge.borrow().as_ref().expect("bridge ready").clone()
    }

    fn read_web(&self, rel: &str) -> Option<Vec<u8>> {
        if let Some(dir) = &self.web {
            let f = dir.join(rel);
            let canon = f.canonicalize().ok()?;
            let base = dir.canonicalize().ok()?;
            if !canon.starts_with(&base) || !canon.is_file() {
                return None;
            }
            return std::fs::read(&canon).ok();
        }
        EMBEDDED.get_file(rel).map(|f| f.contents().to_vec())
    }

    fn has_no_art(&self, id: &str) -> bool {
        self.no_art.lock().unwrap().iter().any(|x| x == id)
    }

    fn remember_no_art(&self, id: &str) {
        let mut g = self.no_art.lock().unwrap();
        if !g.iter().any(|x| x == id) {
            g.push(id.to_string());
        }
        while g.len() > 512 {
            g.remove(0);
        }
    }

    /// Kapak yolu (Kotlin Server.artFile): `pl:` ön eki liste kapağıdır.
    async fn resolve_art(&self, id: &str) -> Option<PathBuf> {
        let lib = &self.core().app.library;
        if let Some(pid) = id.strip_prefix("pl:") {
            let cover = lib.cover_file(pid);
            if cover.is_file() {
                return nonempty(cover);
            }
            let p = lib.playlist(pid)?;
            let hash = p.thumb.as_deref().map(util::java_hash).unwrap_or(0);
            let cached = lib.art_file(&format!("pl:{pid}-{hash}"));
            if !cached.is_file() {
                if let Some(t) = p.thumb.as_deref().filter(|t| !t.is_empty()) {
                    if net::online() {
                        if let Ok(resp) = net::client()
                            .get(t)
                            .header("User-Agent", net::UA)
                            .send()
                            .await
                        {
                            if resp.status().is_success() {
                                if let Ok(b) = resp.bytes().await {
                                    if !b.is_empty() {
                                        let _ = std::fs::write(&cached, &b);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if cached.is_file() {
                return nonempty(cached);
            }
            if let Some(first) = p.songs.first() {
                return self.song_art(first).await;
            }
            return None;
        }
        self.song_art(id).await
    }

    async fn song_art(&self, id: &str) -> Option<PathBuf> {
        let app = &self.core().app;
        let f = app.library.art_file(id);
        if !f.is_file() && !self.has_no_art(id) {
            if let Some(s) = app.library.get(id) {
                if s.is_remote() && net::online() {
                    downloads::save_art(app, &s).await;
                }
            }
            if !f.is_file() {
                self.remember_no_art(id);
            }
        }
        nonempty(f)
    }
}

fn nonempty(p: PathBuf) -> Option<PathBuf> {
    if p.is_file() && std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0) > 0 {
        Some(p)
    } else {
        None
    }
}

async fn handle_req(State(st): State<Arc<LocalServer>>, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    let host = parts
        .headers
        .get("Host")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if host != format!("127.0.0.1:{}", st.port) && host != format!("localhost:{}", st.port) {
        return reply(StatusCode::FORBIDDEN, "text/plain", b"host".to_vec());
    }
    let path = parts.uri.path();
    // Serve the HTML, styles and fonts immediately. The first script makes
    // synchronous bridge calls, so wait here instead of blocking the WebView.
    #[cfg(target_os = "android")]
    if path == "/app.js" || path.starts_with("/fm/") || path.starts_with("/art/") {
        let mut ready = st.bridge.clone();
        if ready.wait_for(Option::is_some).await.is_err() {
            return reply(StatusCode::SERVICE_UNAVAILABLE, "text/plain", Vec::new());
        }
    }
    if let Some(name) = path.strip_prefix("/fm/") {
        return fm(&st, &parts.method, &parts.headers, body, name).await;
    }
    if let Some(id) = path.strip_prefix("/art/") {
        let id = percent_decode(id);
        return art(&st, &id).await;
    }
    if path == "/fm-shim.js" {
        return reply(StatusCode::OK, "text/javascript", SHIM.as_bytes().to_vec());
    }
    static_file(&st, path, parts.uri.query()).await
}

async fn fm(
    st: &LocalServer,
    method: &Method,
    headers: &HeaderMap,
    body: Body,
    name: &str,
) -> Response {
    if *method != Method::POST
        || headers.get("X-FM-Token").and_then(|v| v.to_str().ok()) != Some(st.token.as_str())
    {
        return reply(StatusCode::FORBIDDEN, "text/plain", b"token".to_vec());
    }
    let raw = axum::body::to_bytes(body, 64 * 1024 * 1024)
        .await
        .unwrap_or_default();
    let txt = String::from_utf8_lossy(&raw).trim().to_string();
    let txt = if txt.is_empty() {
        "[]".to_string()
    } else {
        txt
    };
    let args: Vec<Value> = serde_json::from_str::<Value>(&txt)
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();

    let (ty, text) = if bridge::Bridge::is_async(name) {
        ("s".to_string(), st.core().call_async(name, &args).await)
    } else {
        match st.core().call_sync(name, &args) {
            Ok(p) => p,
            Err(()) => {
                return reply(
                    StatusCode::NOT_FOUND,
                    "text/plain",
                    format!("yok: {name}").into_bytes(),
                )
            }
        }
    };
    let mut resp = reply(
        StatusCode::OK,
        "text/plain; charset=utf-8",
        text.into_bytes(),
    );
    resp.headers_mut().insert(
        "X-FM-Type",
        HeaderValue::from_str(&ty).unwrap_or(HeaderValue::from_static("s")),
    );
    resp
}

async fn art(st: &LocalServer, id: &str) -> Response {
    if let Some(path) = st.resolve_art(id).await {
        if let Ok(bytes) = std::fs::read(&path) {
            if !bytes.is_empty() {
                let mut resp = reply(StatusCode::OK, "image/jpeg", bytes);
                resp.headers_mut()
                    .insert("Cache-Control", HeaderValue::from_static("max-age=86400"));
                return resp;
            }
        }
    }
    reply(StatusCode::NOT_FOUND, "text/plain", Vec::new())
}

async fn static_file(st: &LocalServer, path: &str, query: Option<&str>) -> Response {
    let rel = path.trim_start_matches('/');
    let rel = if rel.is_empty() { "index.html" } else { rel };
    let rel = percent_decode(rel);
    let mut bytes = match st.read_web(&rel) {
        Some(b) => b,
        None => return reply(StatusCode::NOT_FOUND, "text/plain", b"yok".to_vec()),
    };
    let name = rel.rsplit('/').next().unwrap_or("").to_string();
    if name == "index.html" {
        // Köprü (window.FM) app.js'ten önce yüklensin; anahtar sayfaya gömülü.
        let mobile = query.map(|q| q.contains("mobile=1")).unwrap_or(false);
        let inject = format!(
            "<script>window.FM_TOKEN=\"{}\";window.FM_ART=\"/art/\";{}</script><script src=\"fm-shim.js\"></script>\n  <script src=\"app.js\"></script>",
            st.token,
            if mobile { "" } else { "window.FM_DESKTOP=true;" },
        );
        let html = String::from_utf8_lossy(&bytes)
            .replace("<script src=\"app.js\"></script>", inject.as_str());
        bytes = html.into_bytes();
    }
    let mut resp = reply(StatusCode::OK, mime_of(&name), bytes);
    // WebView2 eski app.js/css'yi önbellekten göstermesin; her açılışta taze dosya.
    resp.headers_mut()
        .insert("Cache-Control", HeaderValue::from_static("no-store"));
    resp
}

fn reply(code: StatusCode, ctype: &str, body: Vec<u8>) -> Response {
    Response::builder()
        .status(code)
        .header("Content-Type", ctype)
        .body(Body::from(body))
        .expect("yanıt")
}

fn mime_of(name: &str) -> &'static str {
    match name
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_lowercase()
        .as_str()
    {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "woff2" => "font/woff2",
        "gif" => "image/gif",
        "png" => "image/png",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

fn percent_decode(s: &str) -> String {
    percent_encoding::percent_decode_str(s)
        .decode_utf8_lossy()
        .to_string()
}

// ---------------------------------------------------------------------------
// Başlatma (Kotlin desktop/Main.kt)
// ---------------------------------------------------------------------------

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("tokio");
    RT.set(rt).ok();
    app();
}

fn init_bridge() -> Arc<bridge::Bridge> {
    // Veriler: Windows %APPDATA%\fluxtube-music, Linux ~/.local/share/fluxtube-music.
    let data_dir = data_dir();
    let app = Arc::new(ctx::App::new(data_dir));
    // Eski kurulumlarda "radio" false kayıtlıydı. Yeni "Otomatik oynat"
    // anahtarı varsayılan açık olduğu için bir kez true yap.
    if app.prefs.get("autoPlayV").is_empty() {
        app.prefs.set("radio", "true");
        app.prefs.set("autoPlayV", "1");
    }
    app.sc.load(&app);

    // Ağ durumu yoklaması + oturum geri yükleme arka planda.
    {
        let a = app.clone();
        spawn(async move {
            ytmusic::restore(&a).await;
        });
    }
    // İlk tıklamadan önce bir kez visitorData al (arka planda, tıklamayı bekletmez).
    spawn(async {
        crate::ytmusic::prewarm_visitor_data().await;
    });
    spawn(async {
        net::probe_loop().await;
    });

    let version = env!("CARGO_PKG_VERSION").to_string();
    updater::init(&version);

    // mpv IPC yolu: Windows adlandırılmış boru, Unix soket.
    let pid = std::process::id();
    let ipc = if cfg!(windows) {
        format!("\\\\.\\pipe\\fluxtube-mpv-{pid}")
    } else {
        let runtime = std::env::var("XDG_RUNTIME_DIR")
            .unwrap_or_else(|_| std::env::temp_dir().to_string_lossy().to_string());
        PathBuf::from(runtime)
            .join(format!("fluxtube-mpv-{pid}.sock"))
            .to_string_lossy()
            .to_string()
    };
    let player = Arc::new(mpv::MpvPlayer::new(app.clone(), ipc));
    mpv::wire(&player);

    // mpv çekirdeğini başlat (kurulu değilse günlüğe yaz, devam et).
    {
        let p = player.clone();
        spawn(async move {
            if let Err(e) = p.start().await {
                p.app().log.add("ERR", &e);
            }
            // Masaüstünde Discord Rich Presence: çalan şarkı profilinde görünsün.
            #[cfg(not(target_os = "android"))]
            crate::discord_rpc::spawn(p.clone());
        });
    }

    Arc::new(bridge::Bridge::new(app, player, version))
}

#[cfg(target_os = "android")]
fn app() {
    let (publish, ready) = tokio::sync::watch::channel(None);
    std::thread::spawn(move || {
        let core = init_bridge();
        core.app.log.add("SYS", "Android ready");
        let _ = publish.send(Some(core));
    });

    // Reserve the configured origin concurrently with Tauri startup. Only
    // socket readiness is required before the first navigation.
    let server_ready = ready.clone();
    let listener = std::thread::spawn(move || {
        let (token, port, std_listener) = {
            let l = StdListener::bind("127.0.0.1:47615").expect("127.0.0.1:47615");
            l.set_nonblocking(true).ok();
            ("android-local".to_string(), 47615u16, l)
        };
        let state = Arc::new(LocalServer {
            token,
            port,
            bridge: server_ready,
            web: web_dir(),
            no_art: Mutex::new(Vec::new()),
        });
        spawn(async move {
            let listener = tokio::net::TcpListener::from_std(std_listener).expect("Android listener");
            let router = Router::new().fallback(handle_req).with_state(state);
            if let Err(err) = axum::serve(listener, router).await {
                eprintln!("Android HTTP: {err}");
            }
        });
    });
    let builder = tauri::Builder::default();
    let context = tauri::generate_context!();
    listener.join().expect("Android HTTP startup");
    let tauri_app = builder.build(context).expect("tauri");
    tauri_app.run(move |_, event| {
        let Some(core) = ready.borrow().clone() else { return };
        match event {
            tauri::RunEvent::ExitRequested { .. } => {
                core.app.downloads.cancel_all();
                core.player.stop();
            }
            tauri::RunEvent::Exit => core.player.stop(),
            _ => {}
        }
    });
}

#[cfg(not(target_os = "android"))]
fn app() {
    let bridge = init_bridge();
    let app = bridge.app.clone();
    let player = bridge.player.clone();
    let version = env!("CARGO_PKG_VERSION");
    // Arayüz sunucusu: portu şimdi ayır (pencere açılmadan önce bilinsin).
    // Port kalıcı tutulur: böylece webview origin'i (127.0.0.1:<port>) değişmez ve
    // localStorage (ana sayfa önbelleği, tema, kitaplık görünümü) her açılışta korunur.
    #[cfg(not(target_os = "android"))]
    let (token, port, std_listener) = {
        let token = random_token();
        let port_file = app.data_dir.join("ui-port");
        let saved_port: u16 = std::fs::read_to_string(&port_file)
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0);
        let l = if saved_port != 0 {
            StdListener::bind(("127.0.0.1", saved_port))
                .or_else(|_| StdListener::bind("127.0.0.1:0"))
                .expect("127.0.0.1 portu")
        } else {
            StdListener::bind("127.0.0.1:0").expect("127.0.0.1 portu")
        };
        l.set_nonblocking(true).ok();
        let port = l.local_addr().expect("yerel adres").port();
        let _ = std::fs::write(&port_file, port.to_string());
        (token, port, l)
    };
    let web = web_dir();

    let server = Arc::new(LocalServer {
        token: token.clone(),
        port,
        bridge,
        web,
        no_art: Mutex::new(Vec::new()),
    });

    app.log
        .add("SYS", &format!("masaüstü hazır (sürüm {version})"));
    println!("FLUX_READY http://127.0.0.1:{port}/?t={token}");
    std::io::Write::flush(&mut std::io::stdout()).ok();

    let url = tauri::Url::parse(&format!("http://127.0.0.1:{port}/")).expect("adres");

    let srv = server.clone();
    let log_app = app.clone();
    // Webview veri klasörü kalıcı: localStorage (önbellek/tema) açılışlar arası korunur.
    let web_data = app.data_dir.join("webview");
    let background_generation = Arc::new(AtomicU64::new(0));
    let backgrounded = Arc::new(std::sync::atomic::AtomicBool::new(false));

    let tauri_app = tauri::Builder::default()
        .setup(move |handle| {
            // Yerel HTTP köprüsü + arayüz.
            let s = srv.clone();
            spawn(async move {
                match tokio::net::TcpListener::from_std(std_listener) {
                    Ok(l) => {
                        let router = Router::new().fallback(handle_req).with_state(s.clone());
                        if let Err(e) = axum::serve(l, router).await {
                            s.bridge.app.log.add("ERR", &format!("sunucu: {e}"));
                        }
                    }
                    Err(e) => s.bridge.app.log.add("ERR", &format!("dinleyici: {e}")),
                }
            });
            log_app.log.add("SYS", "arayüz hazır");
            #[cfg(not(target_os = "android"))]
            {
            let app_handle = handle.handle().clone();
            let win = tauri::WebviewWindowBuilder::new(
                &app_handle,
                "main",
                tauri::WebviewUrl::External(url.clone()),
            )
            .title("Flux Music")
            .inner_size(1280.0, 820.0)
            .min_inner_size(480.0, 420.0)
            .theme(Some(tauri::Theme::Dark))
            .data_directory(web_data.clone())
            .additional_browser_args(
                "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --disable-extensions --disable-component-update --disable-background-networking",
            )
            .initialization_script("window.FM_MEDIA = true;")
            .build()?;
            #[cfg(windows)]
            {
                if let Ok(h) = win.hwnd() {
                    crate::mpv::set_app_hwnd(h.0 as isize);
                }
            }
            let exit_handle = app_handle.clone();
            let event_win = win.clone();
            let background_log = log_app.clone();
            let background_generation = background_generation.clone();
            let backgrounded = backgrounded.clone();
            win.on_window_event(move |event| {
                if matches!(event, tauri::WindowEvent::CloseRequested { .. }) {
                    exit_handle.exit(0);
                }
                match event {
                    tauri::WindowEvent::Resized(_) => {
                        let hidden = event_win.is_minimized().unwrap_or(false);
                        let was_hidden = backgrounded.swap(hidden, Ordering::SeqCst);
                        if hidden != was_hidden {
                            net::set_ui_visible(!hidden);
                        }
                        if hidden && !was_hidden {
                            let generation = background_generation.fetch_add(1, Ordering::SeqCst) + 1;
                            let delayed_win = event_win.clone();
                            let delayed_generation = background_generation.clone();
                            let delayed_log = background_log.clone();
                            crate::spawn(async move {
                                tokio::time::sleep(std::time::Duration::from_secs(45)).await;
                                if delayed_generation.load(Ordering::SeqCst) != generation
                                    || !delayed_win.is_minimized().unwrap_or(false)
                                {
                                    return;
                                }
                                #[cfg(windows)]
                                if !set_current_process_background(true) {
                                    delayed_log.log.add("WARN", "Windows arka plan güç azaltımı uygulanamadı");
                                }
                                #[cfg(windows)]
                                let _ = delayed_win.with_webview(move |webview| {
                                    let (visibility_ok, memory_ok, action_result) =
                                        set_webview_background(webview, true, delayed_log.clone());
                                    let suspend_ok = action_result.is_ok();
                                    delayed_log.log.add(
                                        if visibility_ok && memory_ok && suspend_ok { "SYS" } else { "WARN" },
                                        &format!("WebView2 arka plan: görünürlük={visibility_ok}, düşük bellek={memory_ok}, askıya alma={action_result:?}"),
                                    );
                                });
                            });
                        } else if was_hidden && !hidden {
                            background_generation.fetch_add(1, Ordering::SeqCst);
                            #[cfg(windows)]
                            if !set_current_process_background(false) {
                                background_log.log.add("WARN", "Windows ön plan güç ayarı geri alınamadı");
                            }
                            let resume_log = background_log.clone();
                            let _ = event_win.with_webview(move |webview| {
                                #[cfg(windows)]
                                {
                                    let (visibility_ok, memory_ok, action_result) =
                                        set_webview_background(webview, false, resume_log.clone());
                                    let resume_ok = action_result.is_ok();
                                    resume_log.log.add(
                                        if visibility_ok && memory_ok && resume_ok { "SYS" } else { "WARN" },
                                        &format!("WebView2 ön plan: görünürlük={visibility_ok}, normal bellek={memory_ok}, devam={action_result:?}"),
                                    );
                                }
                            });
                            crate::spawn(async { net::probe_once().await });
                        }
                    }
                    tauri::WindowEvent::Focused(true) => {
                        if backgrounded.swap(false, Ordering::SeqCst) {
                            background_generation.fetch_add(1, Ordering::SeqCst);
                            net::set_ui_visible(true);
                            #[cfg(windows)]
                            if !set_current_process_background(false) {
                                background_log.log.add("WARN", "Windows ön plan güç ayarı geri alınamadı");
                            }
                            let resume_log = background_log.clone();
                            let _ = event_win.with_webview(move |webview| {
                                #[cfg(windows)]
                                {
                                    let (visibility_ok, memory_ok, action_result) =
                                        set_webview_background(webview, false, resume_log.clone());
                                    let resume_ok = action_result.is_ok();
                                    resume_log.log.add(
                                        if visibility_ok && memory_ok && resume_ok { "SYS" } else { "WARN" },
                                        &format!("WebView2 ön plan: görünürlük={visibility_ok}, normal bellek={memory_ok}, devam={action_result:?}"),
                                    );
                                }
                            });
                            crate::spawn(async { net::probe_once().await });
                        }
                    }
                    _ => {}
                }
            });
            // Windows başlık çubuğunu uygulamanın koyu paletine uydur (aksan rengini ezer).
            #[cfg(windows)]
            style_titlebar(&win);
            #[cfg(not(windows))]
            let _ = &win;
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("tauri");

    let stop_app = app.clone();
    let stop_player = player.clone();
    tauri_app.run(move |_handle, event| match event {
        // Kapanış isteği: indirmeleri iptal et, mpv'yi durdur (quit + kill).
        tauri::RunEvent::ExitRequested { .. } => {
            stop_app.downloads.cancel_all();
            stop_player.stop();
        }
        // Bazı kapanış yollarında ExitRequested atlanabilir; burada da garanti et.
        tauri::RunEvent::Exit => stop_player.stop(),
        _ => {}
    });
}

/// Let Windows reduce scheduling and timer-resolution costs only after the
/// window has remained minimized long enough to suspend the WebView.
#[cfg(windows)]
fn set_current_process_background(background: bool) -> bool {
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, ProcessPowerThrottling, SetProcessInformation,
        PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION, PROCESS_POWER_THROTTLING_STATE,
    };
    let flags =
        PROCESS_POWER_THROTTLING_EXECUTION_SPEED | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION;
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: flags,
        StateMask: if background { flags } else { 0 },
    };
    unsafe {
        SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            &state as *const _ as *const std::ffi::c_void,
            std::mem::size_of_val(&state) as u32,
        ) != 0
    }
}

/// Ask WebView2 to suspend its renderer and trim memory while the app is
/// minimized. MPV is a separate process, so audio continues uninterrupted.
#[cfg(windows)]
fn set_webview_background(
    webview: tauri::webview::PlatformWebview,
    hidden: bool,
    app: Arc<ctx::App>,
) -> (bool, bool, Result<(), String>) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, ICoreWebView2_3, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL,
    };
    use windows_core::Interface;

    let core = match unsafe { webview.controller().CoreWebView2() } {
        Ok(core) => core,
        Err(error) => return (false, false, Err(format!("CoreWebView2: {error:?}"))),
    };
    let v19 = match core.cast::<ICoreWebView2_19>() {
        Ok(webview) => webview,
        Err(error) => return (false, false, Err(format!("ICoreWebView2_19: {error:?}"))),
    };
    let level = COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL(if hidden { 1 } else { 0 });
    let memory_ok = unsafe { v19.SetMemoryUsageTargetLevel(level).is_ok() };
    let v3 = match core.cast::<ICoreWebView2_3>() {
        Ok(webview) => webview,
        Err(error) => return (false, memory_ok, Err(format!("ICoreWebView2_3: {error:?}"))),
    };
    let visibility_ok = unsafe { webview.controller().SetIsVisible(!hidden).is_ok() };
    let action_result = if hidden {
        let callback_app = app.clone();
        let callback =
            webview2_com::TrySuspendCompletedHandler::create(Box::new(move |error, success| {
                let done = error.is_ok() && success;
                callback_app.log.add(
                    if done { "SYS" } else { "WARN" },
                    &format!("WebView2 askıya alma tamamlandı={done}, sonuç={error:?}"),
                );
                Ok(())
            }));
        unsafe {
            v3.TrySuspend(&callback)
                .map_err(|error| format!("TrySuspend: {error:?}"))
        }
    } else {
        unsafe { v3.Resume().map_err(|error| format!("Resume: {error:?}")) }
    };
    (visibility_ok, memory_ok, action_result)
}

/// Windows başlık çubuğunu uygulamanın koyu paletine uydurur: sistem aksan rengini
/// (mor/mavi şerit) geçersiz kılıp arka planı `--bg-0` (#06090f), yazıyı `--text` yapar.
#[cfg(windows)]
fn style_titlebar(win: &tauri::WebviewWindow) {
    use windows_sys::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
    };
    let Ok(h) = win.hwnd() else { return };
    let hwnd = h.0 as windows_sys::Win32::Foundation::HWND;
    // Renkler COLORREF (0x00BBGGRR) biçimindedir.
    let set = |attr: i32, val: u32| unsafe {
        DwmSetWindowAttribute(hwnd, attr as u32, &val as *const u32 as *const _, 4);
    };
    let dark: u32 = 1;
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            &dark as *const u32 as *const _,
            4,
        );
    }
    set(DWMWA_CAPTION_COLOR, 0x000F0906); // #06090f (--bg-0)
    set(DWMWA_TEXT_COLOR, 0x00FFF4EA); // #eaf4ff (--text)
    set(DWMWA_BORDER_COLOR, 0x0016120C); // hafif koyu çerçeve (#0c1216)
}

/// %02x biçiminde rastgele 24 baytlık anahtar (her açılışta değişir).
fn random_token() -> String {
    use rand::RngCore;
    let mut b = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut b);
    b.iter().map(|x| format!("{:02x}", x)).collect()
}

fn arg(name: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

fn data_dir() -> PathBuf {
    if let Some(p) = arg("--data") {
        return PathBuf::from(p);
    }
    // Android: uygulamanın kendi klasörü. TMPDIR = /data/user/0/<paket>/cache.
    #[cfg(target_os = "android")]
    {
        if let Ok(tmp) = std::env::var("TMPDIR") {
            let p = PathBuf::from(tmp);
            if let Some(base) = p.parent() {
                return base.join("files");
            }
        }
        if let Ok(cmd) = std::fs::read_to_string("/proc/self/cmdline") {
            let pkg = cmd.split('\u{0}').next().unwrap_or("").trim().to_string();
            if !pkg.is_empty() {
                return PathBuf::from(format!("/data/data/{pkg}/files"));
            }
        }
        return PathBuf::from("/data/local/tmp/fluxtube-music");
    }
    #[allow(unreachable_code)]
    if cfg!(windows) {
        let base = std::env::var("APPDATA").unwrap_or_else(|_| {
            dirs::home_dir()
                .map(|h| h.join("AppData/Roaming").to_string_lossy().to_string())
                .unwrap_or_default()
        });
        PathBuf::from(base).join("fluxtube-music")
    } else {
        if let Ok(x) = std::env::var("XDG_DATA_HOME") {
            if !x.is_empty() {
                return PathBuf::from(x).join("fluxtube-music");
            }
        }
        dirs::home_dir()
            .unwrap_or_default()
            .join(".local/share/fluxtube-music")
    }
}

/// Arayüz klasörü: `--web` → FLUX_WEB → exe yanı → geliştirme yolları.
fn web_dir() -> Option<PathBuf> {
    if let Some(p) = arg("--web") {
        return Some(PathBuf::from(p));
    }
    if let Ok(p) = std::env::var("FLUX_WEB") {
        if !p.is_empty() {
            return Some(PathBuf::from(p));
        }
    }
    let mut cands: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            cands.push(d.join("web"));
        }
    }
    cands.push(PathBuf::from("web"));
    cands.push(PathBuf::from("tauri-desktop/web"));
    for c in cands {
        if c.join("index.html").is_file() {
            return Some(c);
        }
    }
    None
}
