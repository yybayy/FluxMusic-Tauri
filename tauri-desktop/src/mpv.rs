// Masaüstü oynatıcısı (Kotlin MpvPlayer.kt): sıra mantığı Android'deki ExoPlayer ile aynı,
// sesi mpv çalıyor (JSON IPC). Durum: 1 boşta, 2 yükleniyor, 3 hazır, 4 bitti;
// tekrar 0 kapalı, 1 tek şarkı, 2 tüm sıra.
//
// Kotlin'de her şey tek bir "player" iş parçacığında dönüyordu; burada durum tek bir
// Mutex altında tutulur ve ağ işleri (adres çözme) tokio görevlerine atılır.
use crate::ctx::App;
use crate::library::{Library, Song};
use crate::suggestions::Suggestions;
use crate::util::write_atomic;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicIsize, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, Weak};
use tokio::sync::mpsc::{self, UnboundedSender};

#[cfg(windows)]
type Conn = tokio::net::windows::named_pipe::NamedPipeClient;
#[cfg(unix)]
type Conn = tokio::net::UnixStream;

async fn connect(path: &str) -> std::io::Result<Conn> {
    #[cfg(windows)]
    {
        tokio::net::windows::named_pipe::ClientOptions::new().open(path)
    }
    #[cfg(unix)]
    {
        tokio::net::UnixStream::connect(path).await
    }
}

/// Windows iş nesnesi (job object): mpv alt süreci bu nesneye bağlanır ve
/// `KILL_ON_JOB_CLOSE` ile uygulama kapanınca (normal ya da zorla) mpv de
/// kesin sonlanır — arkada yetim mpv kalmaz.
#[cfg(windows)]
mod job {
    use std::os::windows::io::AsRawHandle;
    use std::sync::OnceLock;
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    static JOB: OnceLock<usize> = OnceLock::new();

    fn handle() -> HANDLE {
        *JOB.get_or_init(|| unsafe {
            let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if h.is_null() {
                return 0;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                h,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const std::ffi::c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            h as usize
        }) as HANDLE
    }

    pub fn assign(child: &std::process::Child) {
        unsafe {
            let jh = handle();
            if jh.is_null() {
                return;
            }
            AssignProcessToJobObject(jh, child.as_raw_handle() as HANDLE);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StreamIssue {
    Engine,
    Offline,
    Unavailable,
    Auth,
    Forbidden,
    Expired,
    Range,
}

impl StreamIssue {
    fn http(code: u64) -> Option<Self> {
        match code {
            401 => Some(Self::Auth),
            403 => Some(Self::Forbidden),
            410 => Some(Self::Expired),
            416 => Some(Self::Range),
            _ => None,
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::Engine => "mpv başlatılamadı. Uygulamayı yeniden açın.",
            Self::Offline => "İnternet bağlantısı bekleniyor.",
            Self::Unavailable => "Akış açılamadı. Yeniden deneyin.",
            Self::Auth => "Sağlayıcı bu parça için oturum veya erişim izni istiyor.",
            Self::Forbidden => "Sağlayıcı akışa erişimi reddetti (403).",
            Self::Expired => "Akış bağlantısının süresi doldu veya bağlantı kaldırıldı.",
            Self::Range => "Sağlayıcı bu oynatma konumunu kabul etmedi (416).",
        }
    }

    // mpv reports a generic end-file error. Never persist the raw log line.
    fn mpv(line: &str) -> Option<Self> {
        let mut words = line.split_whitespace();
        let code = match (words.next()?, words.next()?) {
            ("HTTP", "error") => words.next()?,
            (version, code) if version.starts_with("HTTP/") => code,
            _ => return None,
        };
        Self::http(code.parse().ok()?)
    }
}

struct Preparation {
    id: String,
    task: tokio::task::AbortHandle,
}

#[derive(Default, Clone)]
struct AudioInfo {
    codec: Option<String>,
    hz: Option<u64>,
    bps: Option<u64>,
    nominal: Option<u64>,
}

type Events = mpsc::Receiver<Value>;
#[cfg(not(target_os = "android"))]
mod crossfade;

struct Inner {
    #[cfg(not(target_os = "android"))]
    fade: Option<crossfade::Fade>,
    handoff: Option<Events>,
    mix_attempted: bool,
    mix_serial: u64,
    buffering: bool,
    audio_info: AudioInfo,
    audio_watch: i64,
    preparation: Option<Preparation>,
    items: Vec<String>,
    // Original rank per visible occurrence. Duplicate song IDs are independent.
    original: Option<Vec<usize>>,
    index: i64,
    want: bool,
    state: i32,
    /// Ses motorunda hazır bir parça var mı? Açılışta sıra dosyadan geri yüklenir
    /// ama motor boştur; bu bayrak yanlışsa "çal" akışı yeniden çözer.
    started: bool,
    repeat: i32,
    next_adds: i64,
    load_token: i64,
    history_reported_token: i64,
    pending_seek_ms: i64,
    errors_in_row: i32,
    retried: bool,
    issue: Option<StreamIssue>,
    entry: Option<i64>,
    http_error: Option<StreamIssue>,
    expires: Option<u64>,
    video_active: bool,
    speed: f64,
    volume: i32,
    ab_a: i64,
    ab_b: i64,
}

impl Inner {
    fn insert_items(&mut self, at: usize, ids: Vec<String>, append: bool) {
        if let Some(order) = &mut self.original {
            let rank = if append {
                order.iter().max().map_or(0, |r| r + 1)
            } else if at == 0 {
                0
            } else {
                order[at - 1] + 1
            };
            for r in order.iter_mut().filter(|r| **r >= rank) {
                *r += ids.len();
            }
            order.splice(at..at, rank..rank + ids.len());
        }
        self.items.splice(at..at, ids);
    }

    fn append_items(&mut self, ids: Vec<String>) {
        self.insert_items(self.items.len(), ids, true);
    }

    fn remove_item(&mut self, at: usize) -> String {
        if let Some(order) = &mut self.original {
            order.remove(at);
        }
        if at as i64 > self.index && at as i64 <= self.index + self.next_adds {
            self.next_adds -= 1;
        }
        self.items.remove(at)
    }

    fn restore_order(&mut self) -> bool {
        let Some(order) = self.original.take() else { return false };
        let current = order.get(self.index as usize).copied();
        let mut rows: Vec<_> = order.into_iter().zip(self.items.drain(..)).collect();
        rows.sort_unstable_by_key(|row| row.0);
        if let Some(rank) = current {
            self.index = rows.partition_point(|row| row.0 < rank) as i64;
        }
        self.items.extend(rows.into_iter().map(|(_, id)| id));
        self.next_adds = 0;
        true
    }

    fn upcoming(&self) -> Option<usize> {
        if self.index < 0 || self.repeat == 1 || self.items.is_empty() { return None; }
        let i = self.index as usize + 1;
        if i < self.items.len() { Some(i) }
        else if self.repeat == 2 && self.items.len() > 1 { Some(0) }
        else { None }
    }

    fn cancel_preparation(&mut self) {
        if let Some(old) = self.preparation.take() {
            old.task.abort();
            #[cfg(target_os = "android")]
            crate::mobile::command(&json!({"cmd": "clearnext"}));
        }
    }

    fn advance_load(&mut self) {
        self.cancel_preparation();
        #[cfg(not(target_os = "android"))]
        { self.fade = None; }
        self.mix_attempted = false;
        self.buffering = false;
        self.audio_info = AudioInfo::default();
        self.load_token += 1;
    }
}

pub struct MpvPlayer {
    #[cfg(test)]
    test_stream: Mutex<Option<String>>,
    #[cfg(test)]
    test_connected: AtomicBool,
    app: Arc<App>,
    ipc_path: String,
    tx: Mutex<Option<UnboundedSender<String>>>,
    proc: Mutex<Option<std::process::Child>>,
    inner: Mutex<Inner>,
    mix_ms: AtomicI64,
    paused: AtomicBool,
    pos_ms: AtomicI64,
    dur_ms: AtomicI64,
    queue_ids: Mutex<Vec<String>>,
    /// Öneri motorunun eklediği şarkılar (arayüzde "Otomatik" etiketi).
    auto_ids: Mutex<HashSet<String>>,
    qrev: AtomicI64,
    stopped: AtomicBool,
    pid_file: PathBuf,
    queue_file: PathBuf,
    pub suggestions: Arc<Suggestions>,
    /// Video katmanı (büyük oynatıcıdaki kapak alanı): istenen ekran dikdörtgeni.
    video_rect: Mutex<Option<VideoRect>>,
    video_hwnd: AtomicIsize,
    video_shown: AtomicBool,
    mpv_pid: AtomicU32,
}

#[derive(Clone)]
struct ResolvedStream {
    url: String,
    audio: Option<String>,
    video: bool,
}

impl ResolvedStream {
    fn audio_only(url: String) -> Self {
        ResolvedStream { url, audio: None, video: false }
    }
}

#[derive(Clone, Copy)]
struct VideoRect {
    visible: bool,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    dpr: f64,
}

/// Uygulamanın ana pencere tutamacı (video penceresini sahiplendirmek için).
static APP_HWND: AtomicIsize = AtomicIsize::new(0);

pub fn set_app_hwnd(h: isize) {
    APP_HWND.store(h, Ordering::SeqCst);
}

/// Parcanin akış adresini coz: video parcasinda goruntu+ses, digerinde yalniz ses.
/// Isitma ve onceden cozme ayni yolu kullanir; sonuc onbellekte tutulur.
async fn resolve_yt(video_id: &str, is_video: bool, high: bool, vheight: u32) -> Result<(String, Option<String>), String> {
    if is_video {
        crate::ytmusic::video_streams(video_id, vheight).await
    } else {
        crate::ytmusic::audio_url(video_id, high).await.map(|u| (u, None))
    }
}


impl MpvPlayer {
    pub fn new(app: Arc<App>, ipc_path: String) -> MpvPlayer {
        let data = app.data_dir.clone();
        let volume = app.prefs.get("volume").parse::<i32>().unwrap_or(100);
        MpvPlayer {
            #[cfg(test)]
            test_stream: Mutex::new(None),
            #[cfg(test)]
            test_connected: AtomicBool::new(true),
            app,
            ipc_path,
            tx: Mutex::new(None),
            proc: Mutex::new(None),
            inner: Mutex::new(Inner {
                audio_info: AudioInfo::default(),
                audio_watch: 0,
                preparation: None,
                items: Vec::new(),
                original: None,
                index: -1,
                want: false,
                state: 1,
                started: false,
                repeat: 0,
                next_adds: 0,
                load_token: 0,
                history_reported_token: -1,
                pending_seek_ms: 0,
                errors_in_row: 0,
                retried: false,
                issue: None,
                entry: None,
                http_error: None,
                expires: None,
                video_active: false,
                speed: 1.0,
                volume,
                ab_a: -1,
                ab_b: -1,
                #[cfg(not(target_os = "android"))]
                fade: None,
                handoff: None,
                mix_attempted: false,
                mix_serial: 0,
                buffering: false,
            }),
            mix_ms: AtomicI64::new(0),
            paused: AtomicBool::new(true),
            pos_ms: AtomicI64::new(0),
            dur_ms: AtomicI64::new(0),
            queue_ids: Mutex::new(Vec::new()),
            auto_ids: Mutex::new(HashSet::new()),
            qrev: AtomicI64::new(0),
            stopped: AtomicBool::new(false),
            pid_file: data.join("mpv.pid"),
            queue_file: data.join("queue.json"),
            suggestions: Arc::new(Suggestions::new()),
            video_rect: Mutex::new(None),
            video_hwnd: AtomicIsize::new(0),
            video_shown: AtomicBool::new(false),
            mpv_pid: AtomicU32::new(0),
        }
    }

    /// Arayüzden video alanının dikdörtgenini al (CSS px + dpr).
    pub fn set_video_rect(&self, visible: bool, x: i32, y: i32, w: i32, h: i32, dpr: f64) {
        *self.video_rect.lock().unwrap() = Some(VideoRect { visible, x, y, w, h, dpr });
        #[cfg(target_os = "android")]
        {
            crate::mobile::set_video_rect(visible, x, y, w, h, dpr);
            return;
        }
        self.apply_video_window();
    }

    /// mpv video penceresini uygulama penceresine sahiplendirip kapak alanına
    /// yerleştirir; alan gizliyken (player kapalı / ses parçası) pencereyi gizler.
    /// Ses mpv'de çalmaya devam eder.
    #[cfg(windows)]
    fn apply_video_window(&self) {
        let rect = match *self.video_rect.lock().unwrap() {
            Some(r) => r,
            None => return,
        };
        let pid = self.mpv_pid.load(Ordering::SeqCst);
        if pid == 0 {
            return;
        }
        let mut raw = self.video_hwnd.load(Ordering::SeqCst);
        let mut fresh = false;
        let valid = raw != 0 && win::is_window(raw);
        if !valid {
            raw = win::find_window(pid);
            if raw == 0 {
                self.video_hwnd.store(0, Ordering::SeqCst);
                self.video_shown.store(false, Ordering::SeqCst);
                return;
            }
            win::adopt(raw, APP_HWND.load(Ordering::SeqCst));
            self.video_hwnd.store(raw, Ordering::SeqCst);
            self.video_shown.store(false, Ordering::SeqCst);
            fresh = true;
        }
        if rect.visible {
            let app = APP_HWND.load(Ordering::SeqCst);
            if app != 0 {
                // Alt pencere (child) koordinatları ebeveynin istemci alanına
                // göredir; ekran koordinatı gerekmez. Pencere taşınsa bile
                // Windows alt pencereyi otomatik takip eder.
                let scale = if rect.dpr > 0.0 { rect.dpr } else { 1.0 };
                let x = (rect.x as f64 * scale).round() as i32;
                let y = (rect.y as f64 * scale).round() as i32;
                let w = ((rect.w as f64 * scale).round() as i32).max(1);
                let h = ((rect.h as f64 * scale).round() as i32).max(1);
                win::place(raw, x, y, w, h);
            }
            if !self.video_shown.swap(true, Ordering::SeqCst) {
                win::show(raw, true);
            }
        } else if fresh || self.video_shown.swap(false, Ordering::SeqCst) {
            // mpv video penceresi görünür doğar. Kapak alanı gizliyken (çalar
            // kapalı / ses parçası) pencereyi ekran dışına taşı; SW_HIDE
            // kullanmıyoruz çünkü --force-window=no ile gizlenen pencere
            // mpv tarafından yok edilebilir ve bir daha görünmez.
            win::place(raw, -32000, -32000, 1, 1);
        }
    }

    #[cfg(not(windows))]
    fn apply_video_window(&self) {}

    // --- QueueHost (öneri motoru) ---

    pub fn app(&self) -> &Arc<App> {
        &self.app
    }

    pub fn library(&self) -> &Library {
        &self.app.library
    }

    pub fn ids(&self) -> Vec<String> {
        self.inner.lock().unwrap().items.clone()
    }

    pub fn current_id(&self) -> Option<String> {
        let g = self.inner.lock().unwrap();
        if g.index < 0 {
            None
        } else {
            g.items.get(g.index as usize).cloned()
        }
    }

    pub fn has_next(&self) -> bool {
        let g = self.inner.lock().unwrap();
        g.index + 1 < g.items.len() as i64
    }

    pub fn repeat_off(&self) -> bool {
        self.inner.lock().unwrap().repeat == 0
    }

    pub fn ended(&self) -> bool {
        self.inner.lock().unwrap().state == 4
    }

    pub fn append(self: &Arc<Self>, song: Song, start_now: bool) {
        let idx = {
            let mut g = self.inner.lock().unwrap();
            g.append_items(vec![song.id]);
            g.items.len() - 1
        };
        self.changed();
        if start_now {
            {
                let mut g = self.inner.lock().unwrap();
                g.want = true;
            }
            self.load(idx, 0);
        }
    }

    // --- durum (köprü için) ---

    pub fn qrev(&self) -> i64 {
        self.qrev.load(Ordering::SeqCst)
    }

    pub fn queue_ids(&self) -> Vec<String> {
        self.queue_ids.lock().unwrap().clone()
    }

    pub fn mark_auto(&self, id: &str) {
        self.auto_ids.lock().unwrap().insert(id.to_string());
    }

    pub fn is_auto(&self, id: &str) -> bool {
        self.auto_ids.lock().unwrap().contains(id)
    }

    pub fn unmark_auto(&self, id: &str) {
        self.auto_ids.lock().unwrap().remove(id);
    }

    fn is_playing(&self) -> bool {
        let g = self.inner.lock().unwrap();
        g.state == 3 && g.want && !self.paused.load(Ordering::SeqCst)
    }

    pub fn build_snapshot(&self) -> Value {
        // Read queue identity and transport state from the same revision.
        let (id, want, state, index, count, repeat, shuffled, volume, ab_a, ab_b, issue, audio) = {
            let g = self.inner.lock().unwrap();
            (
                g.items.get(g.index as usize).cloned(),
                g.want,
                g.state,
                g.index,
                g.items.len() as i64,
                g.repeat,
                g.original.is_some(),
                g.volume,
                g.ab_a,
                g.ab_b,
                g.issue,
                (g.state == 3).then(|| g.audio_info.clone()),
            )
        };
        let cur_song = id.and_then(|i| self.app.library.get(&i));
        let cur = cur_song
            .as_ref()
            .map(|s| s.ui_json())
            .unwrap_or(Value::Null);
        // Süre oynatıcıdan gelmediyse (ör. HLS TIME_UNSET) şarkı meta verisinin süresi.
        #[cfg(target_os = "android")]
        let cur = {
            let mut cur = cur;
            if let Some(obj) = cur.as_object_mut() {
                obj.insert("wide".into(), json!(self.inner.lock().unwrap().video_active));
            }
            cur
        };
        let dur_fb = self.dur_ms.load(Ordering::SeqCst);
        let dur_val = if dur_fb > 0 {
            dur_fb
        } else {
            cur_song.as_ref().map(|s| s.duration_sec * 1000).unwrap_or(0)
        };
        json!({
            "ready": true,
            "playing": state == 3 && want && !self.paused.load(Ordering::SeqCst),
            "want": want,
            "state": state,
            "streamError": issue.filter(|_| state == 5).map(StreamIssue::message),
            "index": index,
            "count": count,
            "pos": self.pos_ms.load(Ordering::SeqCst).max(0),
            "dur": dur_val,
            "repeat": repeat,
            "shuffled": shuffled,
            "volume": volume,
            "audio": audio.map(|a| json!({"codec": a.codec, "hz": a.hz, "bps": a.bps})),
            "abA": ab_a,
            "abB": ab_b,
            "cur": cur,
        })
    }

    // --- başlat / durdur ---

    fn kill_orphans(&self) {
        if let Ok(txt) = std::fs::read_to_string(&self.pid_file) {
            if let Some(pid) = txt
                .trim()
                .split(' ')
                .next()
                .and_then(|s| s.parse::<u32>().ok())
            {
                kill_if_mpv(pid);
            }
        }
        let _ = std::fs::remove_file(&self.pid_file);
    }

    async fn launch(&self, exe: &Path, more: &[String]) -> Option<Conn> {
        if self.stopped.load(Ordering::SeqCst) { return None; }
        if !cfg!(windows) {
            let _ = std::fs::remove_file(&self.ipc_path);
        }
        let mut args: Vec<String> = vec![
            "--idle=yes".into(),
            "--no-border".into(),
            "--osc=no".into(),
            "--osd-level=0".into(),
            // On Windows a forced idle window appears before the WebView can
            // supply a video rectangle. Only real video needs a native surface.
            if cfg!(windows) { "--force-window=no" } else { "--force-window=yes" }.into(),
            "--input-default-bindings=no".into(),
            "--no-terminal".into(),
            "--ytdl=no".into(),
            "--no-config".into(),
            "--audio-pitch-correction=yes".into(),
            format!("--input-ipc-server={}", self.ipc_path),
            "--demuxer-max-bytes=16MiB".into(),
            "--demuxer-max-back-bytes=4MiB".into(),
            "--demuxer-readahead-secs=2".into(),
            format!("--user-agent={}", crate::net::UA),
            "--http-header-fields=Accept: */*".into(),
        ];
        #[cfg(windows)]
        args.push("--audio-display=no".into());
        args.extend(more.iter().cloned());
        let mut cmd = std::process::Command::new(exe);
        cmd.args(&args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        crate::util::hide_console(&mut cmd);
        {
            let mut slot = self.proc.lock().unwrap();
            if self.stopped.load(Ordering::SeqCst) || slot.is_some() { return None; }
            let child = match cmd.spawn() {
                Ok(c) => c,
                Err(e) => {
                    self.app
                        .log
                        .add("ERR", &format!("mpv açılamadı (kurulu mu?): {e}"));
                    return None;
                }
            };
            #[cfg(windows)]
            job::assign(&child);
            self.mpv_pid.store(child.id(), Ordering::SeqCst);
            self.video_hwnd.store(0, Ordering::SeqCst);
            self.video_shown.store(false, Ordering::SeqCst);
            *slot = Some(child);
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            {
                let mut g = self.proc.lock().unwrap();
                if self.stopped.load(Ordering::SeqCst) { return None; }
                if let Ok(Some(_)) = g.as_mut()?.try_wait() {
                    *g = None;
                    return None;
                }
            }
            if let Ok(c) = connect(&self.ipc_path).await {
                return Some(c);
            }
            if std::time::Instant::now() > deadline {
                self.reap_engine();
                return None;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }

    pub fn position_ms(&self) -> i64 {
        self.pos_ms.load(Ordering::SeqCst)
    }

    pub fn duration_ms(&self) -> i64 {
        self.dur_ms.load(Ordering::SeqCst)
    }

    /// Android: Kotlin Media3'ten gelen durum.
    #[cfg(target_os = "android")]
    pub fn mobile_status(&self, pos: i64, dur: i64, playing: bool) {
        let mut g = self.inner.lock().unwrap();
        // Yeni parça yüklenirken (state 2) eski parçanın ticker/onEvents
        // olayları konumu saniyelerce geri yazıyordu; ilerleme çubuğu bu
        // yüzden eski konumda kalıp geç sıfırlanıyordu. Konum/süre yazılmaz.
        if g.state != 2 && g.state != 5 {
            self.pos_ms.store(pos.max(0), Ordering::SeqCst);
            if dur > 0 {
                self.dur_ms.store(dur, Ordering::SeqCst);
            }
        }
        self.paused.store(!playing, Ordering::SeqCst);
        if g.state != 2 && g.want && (playing || dur > 0) {
            g.state = 3;
        }
    }

    /// Android: player hazır (Media3 STATE_READY). Süre ve konum güncellenir;
    /// duraklat/çal durumu `want` bayrağında kalır.
    #[cfg(any(target_os = "android", test))]
    pub fn mobile_ready(self: &Arc<Self>, pos: i64, dur: i64) {
        self.pos_ms.store(pos.max(0), Ordering::SeqCst);
        if dur > 0 {
            self.dur_ms.store(dur, Ordering::SeqCst);
        }
        let mut g = self.inner.lock().unwrap();
        g.pending_seek_ms = 0;
        g.started = true;
        g.state = 3;
        g.errors_in_row = 0;
        g.issue = None;
        drop(g);
        self.sync_preload_now();
    }

    /// Android: player hatası (Media3 onPlayerError).
    #[cfg(any(target_os = "android", test))]
    pub fn mobile_error(self: &Arc<Self>, token: i64, code: u64, expired: bool, pos: i64, io: bool) {
        {
            let g = self.inner.lock().unwrap();
            if token != g.load_token { return; }
            if g.state == 3 && pos >= 0 { self.pos_ms.store(pos, Ordering::SeqCst); }
        }
        let issue = match StreamIssue::http(code) {
            Some(StreamIssue::Auth) => Some(StreamIssue::Auth),
            _ if expired => Some(StreamIssue::Expired),
            other => other,
        };
        self.stream_failed(token, issue, !io && issue.is_none());
    }

    #[cfg(target_os = "android")]
    pub fn accepts_event(&self, token: i64) -> bool {
        self.inner.lock().unwrap().load_token == token
    }

    // Only the failed load can consume a confirmed offline -> online transition.
    fn waiting(&self, token: i64) -> bool {
        let g = self.inner.lock().unwrap();
        !self.stopped.load(Ordering::SeqCst) && g.load_token == token && g.state == 5 && g.want
    }

    fn network_result(self: &Arc<Self>, token: i64, online: bool) -> bool {
        let mut g = self.inner.lock().unwrap();
        if self.stopped.load(Ordering::SeqCst) || g.load_token != token || g.state != 5 || !g.want {
            return false;
        }
        if !online {
            g.issue = Some(StreamIssue::Offline);
            return true;
        }
        if g.issue != Some(StreamIssue::Offline) {
            // Online throughout: provider failure. Do not retry on unrelated network events.
            g.want = false;
            return false;
        }
        let Some(id) = g.items.get(g.index as usize).cloned() else { return false };
        let next = self.resume_load(&mut g);
        g.retried = false;
        g.issue = None;
        drop(g);
        self.start_stream(id, next);
        false
    }

    fn resume_load(&self, g: &mut Inner) -> i64 {
        if g.history_reported_token == g.load_token { g.history_reported_token += 1; }
        g.advance_load();
        g.state = 2;
        g.entry = None;
        g.started = false;
        g.pending_seek_ms = self.position_ms().max(0);
        g.load_token
    }

    #[cfg(target_os = "android")]
    pub fn network_ready(self: &Arc<Self>) {
        let token = self.inner.lock().unwrap().load_token;
        let me = self.clone();
        crate::spawn(async move {
            crate::net::probe_once().await;
            if crate::net::online() && me.inner.lock().unwrap().issue == Some(StreamIssue::Offline) {
                me.network_result(token, true);
            }
        });
    }

    fn watch_network(self: &Arc<Self>, token: i64) {
        let me = self.clone();
        crate::spawn(async move {
            let mut delay = 2;
            while me.waiting(token) {
                #[cfg(not(test))]
                let online = {
                    crate::net::probe_once().await;
                    crate::net::online()
                };
                #[cfg(test)]
                let online = me.test_connected.load(Ordering::SeqCst);
                if !me.network_result(token, online) { break; }
                tokio::time::sleep(std::time::Duration::from_secs(delay)).await;
                delay = (delay * 2).min(15);
            }
        });
    }

    /// Android: ExoPlayer önceden hazırlanan sıradaki parçaya kendisi geçti
    /// (arada boşluk yok). Sıra dizinini ilerlet; yeni çözümleme/load yok.
    #[cfg(any(target_os = "android", test))]
    pub fn mobile_advanced(self: &Arc<Self>, adv_id: &str, load: i64) {
        let (cur_id, id, want) = {
            let mut g = self.inner.lock().unwrap();
            if load != g.load_token + 1 || self.stopped.load(Ordering::SeqCst) { return; }
            let Some(next_idx) = g.upcoming().filter(|&i| g.items[i] == adv_id) else {
                // AUTO raced clearNext. Stop the removed item and follow the live queue.
                #[cfg(target_os = "android")]
                crate::mobile::command(&json!({"cmd": "stop"}));
                drop(g);
                self.on_ended();
                return;
            };
            let cur_id = g.items.get(g.index as usize).cloned();
            g.index = next_idx as i64;
            g.preparation.take();
            g.retried = false;
            g.issue = None;
            #[cfg(target_os = "android")]
            { g.video_active = false; }
            g.next_adds = 0;
            g.state = 3;
            g.started = true;
            g.advance_load();
            g.pending_seek_ms = 0;
            g.ab_a = -1;
            g.ab_b = -1;
            (cur_id, g.items[next_idx].clone(), g.want)
        };
        self.sync_preload_now();
        if let Some(s) = cur_id.and_then(|id| self.app.library.get(&id)) {
            self.app.taste.record_finish(&s.id, &s.artist);
        }
        self.app.history.flush_open();
        self.pos_ms.store(0, Ordering::SeqCst);
        let dur = self
            .app
            .library
            .get(&id)
            .map(|s| s.duration_sec * 1000)
            .unwrap_or(0);
        self.dur_ms.store(dur, Ordering::SeqCst);
        if let Some(s) = self.app.library.get(&id) {
            self.app.taste.record_start(&s);
        }
        self.app.library.mark_played_nowrite(&id);
        if want {
            self.report_yt_history();
        }
        self.kick_suggestions();
        let me_save = self.clone();
        crate::spawn(async move {
            me_save.save();
        });
        let _ = self.build_snapshot();
    }

    /// Android: parça bitti (Media3 STATE_ENDED).
    #[cfg(target_os = "android")]
    pub fn mobile_ended(self: &Arc<Self>) {
        // Yükleme sırasında gelen ENDED eski parçanındır (yeni akış hazırlanıyor);
        // kabul edilirse sıra yanlış ilerler / oynatma durur. Yok say.
        if self.inner.lock().unwrap().state == 2 {
            return;
        }
        self.on_ended();
    }

    pub async fn start(self: &Arc<Self>) -> Result<(), String> {
        #[cfg(target_os = "android")]
        {
            crate::mobile::bind(self);
            crate::mobile::bind_app(&self.app);
            self.restore();
            let _ = self.build_snapshot();
            self.spawn_loops();
            return Ok(());
        }
        #[cfg(not(target_os = "android"))]
        self.kill_orphans();
        let conn = self.open_engine().await?;
        let reader = self.configure_engine(conn, false);
        self.restore();
        let _ = self.build_snapshot();
        self.spawn_loops();
        let me = self.clone();
        crate::spawn(async move { me.supervise(reader).await });
        Ok(())
    }

    async fn open_engine(&self) -> Result<Conn, String> {
        let exe = crate::desktop::tool("mpv").ok_or_else(|| {
            if cfg!(windows) {
                "mpv bulunamadı. Kur: winget install mpv-player.mpv-CI.MSVC".to_string()
            } else {
                "mpv bulunamadı. Linux'ta kur: sudo apt install mpv".to_string()
            }
        })?;
        // FLUX_MPV_ARGS: ek mpv ayarları (ör. ses kartı olmayan test makinesinde --ao=null).
        let extra: Vec<String> = std::env::var("FLUX_MPV_ARGS")
            .unwrap_or_default()
            .split(' ')
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .collect();
        // Windows'ta mpv kendini sistem medya denetimlerine yazmasın (eski mpv'de bu ayar yok).
        let own: Vec<String> = if cfg!(windows) {
            vec!["--media-controls=no".into()]
        } else {
            Vec::new()
        };
        let mut first = own.clone();
        first.extend(extra.iter().cloned());
        let conn = match self.launch(&exe, &first).await {
            Some(c) => c,
            None => {
                if !own.is_empty() {
                    self.launch(&exe, &extra)
                        .await
                        .ok_or_else(|| format!("mpv açılamadı ({})", exe.display()))?
                } else {
                    return Err(format!("mpv açılamadı ({})", exe.display()));
                }
            }
        };
        Ok(conn)
    }

    // Serialize attachment with load submission. During a restart the user can
    // pause, clear or select another track. Only the latest intent survives.
    fn configure_engine(self: &Arc<Self>, conn: Conn, restart: bool) -> tokio::task::JoinHandle<()> {
        let mut g = self.inner.lock().unwrap();
        let pid = self.mpv_pid.load(Ordering::SeqCst);
        if self.stopped.load(Ordering::SeqCst) { return tokio::spawn(async {}); }
        write_atomic(&self.pid_file, format!("{pid} 0").as_bytes());
        let reader = self.attach(conn);
        self.send_cmd(json!(["set_property", "pause", true]));
        self.observe_transport();
        self.send_cmd(json!(["set_property", "volume", g.volume]));
        self.send_cmd(json!(["set_property", "speed", g.speed]));
        self.configure_audio();
        if restart && matches!(g.state, 2 | 3) {
            let token = self.resume_load(&mut g);
            if let Some(id) = g.items.get(g.index as usize).cloned().filter(|_| g.want) {
                self.start_stream(id, token);
            } else {
                g.state = 1;
            }
        }
        reader
    }

    fn reap_engine(&self) {
        let mut slot = self.proc.lock().unwrap();
        if let Some(child) = slot.as_mut() {
            let _ = child.kill();
            if child.wait().is_ok() { *slot = None; }
        }
        self.mpv_pid.store(0, Ordering::SeqCst);
        self.video_hwnd.store(0, Ordering::SeqCst);
        self.video_shown.store(false, Ordering::SeqCst);
    }

    // One supervisor owns successive readers. No new timers, queue restores
    // or process launches from the writer side of a broken connection.
    async fn supervise(self: Arc<Self>, mut reader: tokio::task::JoinHandle<()>) {
        let mut restarts = std::collections::VecDeque::new();
        loop {
            let _ = reader.await;
            if self.stopped.load(Ordering::SeqCst) { return; }
            self.app.log.add("ERR", "mpv bağlantısı kapandı");
            *self.tx.lock().unwrap() = None;
            self.paused.store(true, Ordering::SeqCst);
            #[cfg(not(target_os = "android"))]
            self.cancel_mix(&mut self.inner.lock().unwrap());
            self.reap_engine();
            let now = std::time::Instant::now();
            restarts.retain(|t| now.duration_since(*t).as_secs() < 30);
            if restarts.len() < 3 {
                restarts.push_back(now);
                if let Ok(conn) = self.open_engine().await {
                    reader = self.configure_engine(conn, true);
                    continue;
                }
            }
            if !self.stopped.load(Ordering::SeqCst) {
                let mut g = self.inner.lock().unwrap();
                g.advance_load();
                g.started = false;
                g.want = false;
                g.issue = Some(StreamIssue::Engine);
                g.state = 5;
            }
            return;
        }
    }

    /// Ayarlara göre mpv ses özelliklerini uygula. ReplayGain yalnızca etiket
    /// taşıyan dosyalarda (yerel/albüm) etki eder; YouTube/SoundCloud akışında
    /// etiket yoktur, bu yüzden sessizce etkisiz kalır (sahte uygulama yok).
    /// Clipping koruması için --replaygain-clip=no ve preamp -6 dB kullanılır.
    pub fn apply_audio_prefs(&self) {
        self.configure_audio();
        #[cfg(not(target_os = "android"))]
        {
            let mut g = self.inner.lock().unwrap();
            self.cancel_mix(&mut g);
            g.mix_attempted = false;
        }
    }

    fn configure_audio(&self) {
        let secs = self.app.prefs.get("crossfadeSecs").parse::<i64>().unwrap_or(0);
        self.mix_ms.store(secs.clamp(0, 12) * 1000, Ordering::Relaxed);
        let (norm, gapless) = {
            let p = &self.app.prefs;
            (p.get("normalize"), p.get("gapless") != "false")
        };
        match norm.as_str() {
            "track" => {
                self.send_cmd(json!(["set_property", "replaygain", "track"]));
                self.send_cmd(json!(["set_property", "replaygain-preamp", -6.0]));
                self.send_cmd(json!(["set_property", "replaygain-clip", false]));
                self.send_cmd(json!(["set_property", "replaygain-fallback", 0.0]));
            }
            "album" => {
                self.send_cmd(json!(["set_property", "replaygain", "album"]));
                self.send_cmd(json!(["set_property", "replaygain-preamp", -6.0]));
                self.send_cmd(json!(["set_property", "replaygain-clip", false]));
                self.send_cmd(json!(["set_property", "replaygain-fallback", 0.0]));
            }
            _ => {
                self.send_cmd(json!(["set_property", "replaygain", "no"]));
            }
        }
        self.send_cmd(json!([
            "set_property",
            "gapless-audio",
            if gapless { "yes" } else { "no" }
        ]));
    }

    fn observe_transport(&self) {
        self.send_cmd(json!(["request_log_messages", "warn"]));
        self.send_cmd(json!(["observe_property", 1, "pause"]));
        self.send_cmd(json!(["observe_property", 2, "time-pos"]));
        self.send_cmd(json!(["observe_property", 3, "duration"]));
        self.send_cmd(json!(["observe_property", 4, "paused-for-cache"]));
    }

    /// A-B aralığı: B noktasından sonra A'ya dön (yalnız aynı parça, çalarken).
    fn tick_ab(&self) {
        let (a, b) = {
            let g = self.inner.lock().unwrap();
            (g.ab_a, g.ab_b)
        };
        if a < 0 || b <= a {
            return;
        }
        let pos = self.pos_ms.load(Ordering::SeqCst);
        if pos >= b {
            self.send_cmd(json!(["seek", a as f64 / 1000.0, "absolute"]));
        }
    }

    pub fn set_ab(&self, which: &str, ms: i64) {
        let mut g = self.inner.lock().unwrap();
        #[cfg(not(target_os = "android"))]
        self.cancel_mix(&mut g);
        g.mix_attempted = false;
        match which {
            "a" => g.ab_a = ms.max(0),
            "b" => g.ab_b = ms.max(0),
            _ => {
                g.ab_a = -1;
                g.ab_b = -1;
            }
        }
    }

    fn spawn_loops(self: &Arc<Self>) {
        // Saniyede bir: oneri motoru ve gecmis kaydi.
        let me = self.clone();
        crate::spawn(async move {
            let mut t = tokio::time::interval(std::time::Duration::from_secs(1));
            t.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            t.tick().await; // ilk anlık tıkı atla (Kotlin: 1 sn gecikme)
            loop {
                t.tick().await;
                let playing = me.is_playing();
                let pos = me.pos_ms.load(Ordering::SeqCst);
                let dur = me.dur_ms.load(Ordering::SeqCst);
                let current = me.current_id();
                if playing {
                    if let Some(c) = current.as_ref().and_then(|id| me.app.library.get(id)) {
                        me.app.history.add_seconds(&c.id, 1, &c.title, &c.artist, &c.album);
                    }
                    me.tick_ab();
                }
                me.suggestions.near_end(playing, dur, pos);
                // Also catch connectivity returning after an offline queue edit.
                if playing && dur > 0 && (pos < 3_000 || dur - pos <= 15_000) {
                    me.sync_preload_now();
                }
            }
        });
        // Video penceresi: mpv penceresi geç oluşabilir; 80 ms'de bir konumu ve
        // görünürlüğü eşitle (değişmediyse yalnızca birkaç atomik okuma).
        #[cfg(windows)]
        {
            let me3 = self.clone();
            crate::spawn(async move {
                // Çocuk (child) pencere taşımayı Windows otomatik yapar; burada
                // yalnızca boyut/düzen değişikliklerini yakalamak için periyodik
                // kontrol yeterlidir.
                let mut t = tokio::time::interval(std::time::Duration::from_millis(33));
                t.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                t.tick().await;
                loop {
                    t.tick().await;
                    me3.apply_video_window();
                }
            });
        }
        // 30 saniyede bir çalarken sıra konumunu kaydet.
        let me2 = self.clone();
        crate::spawn(async move {
            let mut t = tokio::time::interval(std::time::Duration::from_secs(30));
            t.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            t.tick().await;
            loop {
                t.tick().await;
                if me2.is_playing() {
                    me2.save();
                }
            }
        });
    }

    /// IPC bağlantısını tak: yazıcı ve okuyucu görevlerini başlat.
    fn attach(self: &Arc<Self>, conn: Conn) -> tokio::task::JoinHandle<()> {
        let mut events = self.events(conn);
        let me = self.clone();
        tokio::spawn(async move {
            while let Some(o) = events.recv().await {
                let ended = o["event"] == "end-file";
                me.handle_event(o);
                if ended {
                    let mut g = me.inner.lock().unwrap();
                    if let Some(next) = g.handoff.take() { events = next; }
                }
            }
        })
    }

    fn events(&self, conn: Conn) -> Events {
        let (rd, wr) = tokio::io::split(conn);
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        *self.tx.lock().unwrap() = Some(tx);
        tokio::spawn(async move {
            use tokio::io::AsyncWriteExt;
            let mut wr = wr;
            while let Some(line) = rx.recv().await {
                if wr.write_all(line.as_bytes()).await.is_err() {
                    break;
                }
                let _ = wr.flush().await;
            }
        });
        let (out, events) = mpsc::channel(128);
        tokio::spawn(async move {
            use tokio::io::AsyncBufReadExt;
            let mut rd = tokio::io::BufReader::new(rd);
            let mut line = String::new();
            loop {
                line.clear();
                match rd.read_line(&mut line).await {
                    Ok(0) => break,
                    Ok(_) => {
                        if let Ok(o) = serde_json::from_str::<Value>(line.trim()) {
                            if out.send(o).await.is_err() { break; }
                        }
                    }
                    Err(_) => break,
                }
            }
        });
        events
    }

    pub fn stop(self: &Arc<Self>) {
        let mut g = self.inner.lock().unwrap();
        if self.stopped.swap(true, Ordering::SeqCst) {
            return; // zaten durduruldu (birden çok kapanış olayı)
        }
        g.advance_load();
        g.want = false;
        drop(g);
        #[cfg(target_os = "android")]
        {
            self.save();
            crate::mobile::command(&json!({"cmd": "stop"}));
            return;
        }
        self.app.history.flush_open();
        self.save();
        self.send_cmd(json!(["quit"]));
        std::thread::sleep(std::time::Duration::from_millis(1500));
        self.reap_engine();
        *self.tx.lock().unwrap() = None;
        if !cfg!(windows) {
            let _ = std::fs::remove_file(&self.ipc_path);
        }
        let _ = std::fs::remove_file(&self.pid_file);
    }

    // --- mpv IPC ---

    fn send_cmd(&self, cmd: Value) {
        #[cfg(target_os = "android")]
        {
            self.mobile_send(&cmd);
            return;
        }
        #[allow(unreachable_code)]
        self.send_ipc(json!({ "command": cmd }));
    }

    fn send_ipc(&self, request: Value) {
        let line = format!("{request}\n");
        if let Some(tx) = self.tx.lock().unwrap().as_ref() {
            let _ = tx.send(line);
        }
    }

    pub fn set_speed(&self, speed: f64) {
        if (0.5..=2.0).contains(&speed) {
            let mut g = self.inner.lock().unwrap();
            g.speed = speed;
            #[cfg(not(target_os = "android"))]
            g.deck_command(json!(["set_property", "speed", speed]));
            #[cfg(target_os = "android")]
            drop(g);
            self.send_cmd(json!(["set_property", "speed", speed]));
        }
    }

    /// Android: mpv IPC komutlarını Kotlin komutlarına çevir.
    #[cfg(target_os = "android")]
    fn mobile_send(&self, cmd: &Value) {
        let arr = match cmd.as_array() {
            Some(a) => a,
            None => return,
        };
        let name = arr.first().and_then(|x| x.as_str()).unwrap_or("");
        match name {
            "set_property" => {
                let prop = arr.get(1).and_then(|x| x.as_str()).unwrap_or("");
                let v = arr.get(2).cloned().unwrap_or(Value::Null);
                match prop {
                    "pause" => {
                        let pause = v.as_bool().unwrap_or(true);
                        crate::mobile::command(&json!({
                            "cmd": if pause { "pause" } else { "play" }
                        }));
                    }
                    "volume" => crate::mobile::command(
                        &json!({"cmd": "volume", "v": v.as_i64().unwrap_or(100)}),
                    ),
                    "speed" => crate::mobile::command(
                        &json!({"cmd": "speed", "v": v.as_f64().unwrap_or(1.0)}),
                    ),
                    _ => {}
                }
            }
            "seek" => {
                let sec = arr.get(1).and_then(|x| x.as_f64()).unwrap_or(0.0);
                crate::mobile::command(&json!({"cmd": "seek", "ms": (sec * 1000.0) as i64}));
            }
            "stop" | "quit" => crate::mobile::command(&json!({"cmd": "stop"})),
            _ => {}
        }
    }

    fn handle_event(self: &Arc<Self>, o: Value) {
        let ev = o.get("event").and_then(|x| x.as_str()).unwrap_or("");
        match ev {
            "" => {
                if let (Some(token), Some(entry)) = (o["request_id"].as_i64(), o["data"]["playlist_entry_id"].as_i64()) {
                    let mut g = self.inner.lock().unwrap();
                    if token == g.load_token {
                        g.entry = Some(entry);
                        g.http_error = None;
                    }
                }
            }
            "log-message" => {
                if let Some(issue) = o["text"].as_str().and_then(StreamIssue::mpv) {
                    let mut g = self.inner.lock().unwrap();
                    if g.entry.is_some() { g.http_error = Some(issue); }
                }
            }
            "file-loaded" | "playback-restart" | "end-file" if self.inner.lock().unwrap().entry.is_none() => return,
            "property-change" => match o.get("name").and_then(|x| x.as_str()).unwrap_or("") {
                "pause" => {
                    let v = o.get("data").and_then(|x| x.as_bool()).unwrap_or(true);
                    self.paused.store(v, Ordering::SeqCst);
                }
                "time-pos" => {
                    if let Some(d) = o.get("data").and_then(|x| x.as_f64()) {
                        // Yeni parça yüklenirken (state 2) eski parçanın konum
                        // güncellemelerini yoksay; konum yeni parçanın başlangıcında kalsın.
                        let mut g = self.inner.lock().unwrap();
                        if g.state == 3 {
                            self.pos_ms.store((d * 1000.0) as i64, Ordering::SeqCst);
                            #[cfg(not(target_os = "android"))]
                            if self.mix_ms.load(Ordering::Relaxed) > 0 || g.fade.is_some() {
                                self.tick_mix(&mut g);
                            }
                        }
                    }
                }
                #[cfg(not(target_os = "android"))]
                "paused-for-cache" => {
                    let mut g = self.inner.lock().unwrap();
                    g.buffering = o["data"] == true;
                    if g.buffering { self.cancel_mix(&mut g); }
                }
                key @ ("current-tracks/audio" | "audio-params/samplerate" | "audio-bitrate") => {
                    let mut g = self.inner.lock().unwrap();
                    if g.entry.is_none() || o["id"].as_i64() != Some(10 + g.load_token) { return; }
                    let info = &mut g.audio_info;
                    let data = &o["data"];
                    let positive = |v: &Value| v.as_f64().filter(|x| *x > 0.).map(|x| x.round() as u64);
                    match key {
                        "current-tracks/audio" => {
                            info.codec = data["codec"].as_str().map(str::to_owned);
                            info.nominal = positive(&data["demux-bitrate"]);
                            if info.bps.is_none() { info.bps = info.nominal; }
                        }
                        "audio-bitrate" => info.bps = positive(data).or(info.nominal),
                        _ => info.hz = positive(data),
                    }
                }
                "duration" => {
                    if let Some(d) = o.get("data").and_then(|x| x.as_f64()) {
                        self.dur_ms.store((d * 1000.0) as i64, Ordering::SeqCst);
                    }
                }
                _ => {}
            },
            "file-loaded" => self.on_loaded(),
            "playback-restart" => {
                {
                    let mut g = self.inner.lock().unwrap();
                    if g.entry.is_none() { return; }
                    g.http_error = None;
                    g.issue = None;
                    if g.state == 2 {
                        g.state = 3;
                    }
                }
                self.report_yt_history();
            }
            "end-file" => {
                let reason = o
                    .get("reason")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                let (token, issue) = {
                    let mut g = self.inner.lock().unwrap();
                    if g.entry != o["playlist_entry_id"].as_i64() { return; }
                    if reason != "error" { g.entry = None; }
                    let mut issue = g.http_error.take();
                    if issue != Some(StreamIssue::Auth) && (reason == "error" || issue.is_some())
                        && g.expires.is_some_and(|exp| exp <= crate::util::now_ms() as u64 / 1000)
                    {
                        issue = Some(StreamIssue::Expired);
                    }
                    (g.load_token, issue)
                };
                match reason.as_str() {
                    "error" => self.stream_failed(token, issue, false),
                    "eof" if issue.is_some() => self.stream_failed(token, issue, false),
                    // A truncated HTTP response can end with eof instead of error.
                    "eof" if self.duration_ms() - self.position_ms() > 5_000
                        && self.current_id().and_then(|id| self.app.library.get(&id))
                            .is_some_and(|s| s.is_remote() && !s.offline()) =>
                        self.stream_failed(token, None, false),
                    #[cfg(not(target_os = "android"))]
                    "eof" if self.promote(token) => {}
                    "eof" => self.on_ended(),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    // --- çalma ---

    /// i. şarkıyı yükle; adresi arka planda çözülür (indirilmişse dosya, değilse akış).
    fn load(self: &Arc<Self>, i: usize, start_ms: i64) {
        self.app.history.flush_open();
        // Atlama tespiti: çalan bir şarkıdan ilk 30 sn içinde başka şarkıya geçildiyse
        // zevk profilinde eksi puan ver (bitmesine yakın geçişler atlama sayılmaz).
        let (prev_id, prev_pos) = {
            let g = self.inner.lock().unwrap();
            if g.state == 3 && g.want && !self.paused.load(Ordering::SeqCst) {
                (
                    g.items.get(g.index.max(0) as usize).cloned(),
                    self.pos_ms.load(Ordering::SeqCst),
                )
            } else {
                (None, 0)
            }
        };
        let (id, tok) = {
            let mut g = self.inner.lock().unwrap();
            if self.stopped.load(Ordering::SeqCst) || g.issue == Some(StreamIssue::Engine) {
                g.want = false;
                return;
            }
            if i >= g.items.len() {
                return;
            }
            // Let playback join the provider's in-flight resolution on a manual skip.
            if g.preparation.as_ref().is_some_and(|job| job.id == g.items[i]) {
                g.preparation.take();
                #[cfg(target_os = "android")]
                crate::mobile::command(&json!({"cmd": "clearnext"}));
            }
            g.index = i as i64;
            #[cfg(target_os = "android")]
            { g.video_active = false; }
            g.next_adds = 0;
            g.state = 2;
            g.started = false;
            g.retried = false;
            g.issue = None;
            g.entry = None;
            g.advance_load();
            g.pending_seek_ms = start_ms;
            // Publish identity, position and silence together, even during engine restart.
            self.pos_ms.store(start_ms, Ordering::SeqCst);
            self.send_cmd(json!(["set_property", "pause", true]));
            g.ab_a = -1;
            g.ab_b = -1;
            (g.items[i].clone(), g.load_token)
        };
        if prev_pos > 500 && prev_pos < 30_000 {
            if let Some(prev) = prev_id.filter(|p| p != &id) {
                if let Some(s) = self.app.library.get(&prev) {
                    self.app.taste.record_skip(&prev, &s.artist);
                }
            }
        }
        if let Some(s) = self.app.library.get(&id) {
            self.app.taste.record_start(&s);
        }
        let dur = self
            .app
            .library
            .get(&id)
            .map(|s| s.duration_sec * 1000)
            .unwrap_or(0);
        self.dur_ms.store(dur, Ordering::SeqCst);
        self.app.library.mark_played_nowrite(&id);
        self.kick_suggestions();
        // Kuyruk kaydını arka planda yap: disk yazımı oynatma başlangıcını
        // geciktirmesin.
        let me_save = self.clone();
        crate::spawn(async move { me_save.save(); });
        self.start_stream(id, tok);
    }

    fn start_stream(self: &Arc<Self>, id: String, tok: i64) {
        #[cfg(target_os = "android")]
        let play_video = self.app.prefs.get("playMusicVideos") == "true";
        let me = self.clone();
        crate::spawn(async move {
            #[cfg(target_os = "android")]
            let res = me.resolve(&id, play_video).await;
            #[cfg(not(target_os = "android"))]
            let res = me.resolve(&id).await;
            if me.stopped.load(Ordering::SeqCst) || me.inner.lock().unwrap().load_token != tok {
                return;
            }
            match res {
                Ok(u) => {
                    #[cfg(not(target_os = "android"))]
                    println!("FLUX akış hazır (video={})", u.video);

                    // Önce yeni dosyayı yükle (eski ses kesilir), sonra istenen
                    // duraklat/çal durumunu uygula — eski parça arada duyulmaz.
                    // Video akışı ayrı ses dosyası gerektiriyorsa (YouTube DASH)
                    // aynı dosya girişine ekle: mpv ikisini tek zaman çizelgesinde
                    // senkron oynatır.
                    #[cfg(target_os = "android")]
                    {
                        let Some(song) = me.app.library.get(&id) else { return };
                        let mut g = me.inner.lock().unwrap();
                        if g.load_token != tok || me.stopped.load(Ordering::SeqCst) { return; }
                        g.video_active = u.video;
                        crate::mobile::command(&json!({
                            "cmd": "load", "url": u.url, "audio": u.audio.as_deref().unwrap_or(""),
                            "video": u.video, "id": id, "title": song.title, "artist": song.artist,
                            "art": song.thumb, "durMs": song.duration_sec * 1000, "play": g.want,
                            "load": tok, "startMs": g.pending_seek_ms.max(0)
                        }));
                    }
                    #[cfg(not(target_os = "android"))]
                    {
                        let command = match &u.audio {
                            Some(a) => json!(["loadfile", u.url, "replace", -1, format!("audio-files-append={a}")]),
                            None => json!(["loadfile", u.url, "replace"]),
                        };
                        let mut g = me.inner.lock().unwrap();
                        if g.load_token != tok || me.stopped.load(Ordering::SeqCst) { return; }
                        g.video_active = u.video;
                        me.mix_volume(&g);
                        g.expires = std::iter::once(u.url.as_str()).chain(u.audio.as_deref())
                            .filter_map(crate::ytmusic::stream_expiry).min();
                        me.send_ipc(json!({"command": command, "request_id": tok}));
                    }
                    me.apply_video_window();
                    {
                        let g = me.inner.lock().unwrap();
                        if g.load_token != tok || me.stopped.load(Ordering::SeqCst) { return; }
                        me.send_cmd(json!(["set_property", "pause", !g.want]));
                    }
                    // Android: 15 sn içinde ses başlamazsa hata göster; arayüz sonsuz
                    // "yükleniyor" durumunda kalmasın.
                    #[cfg(target_os = "android")]
                    {
                        let me2 = me.clone();
                        let tok2 = tok;
                        crate::spawn(async move {
                            tokio::time::sleep(std::time::Duration::from_secs(15)).await;
                            let (st, cur_tok) = {
                                let g = me2.inner.lock().unwrap();
                                (g.state, g.load_token)
                            };
                            // Parça değiştiyse eski denemenin zaman aşımı yeni parçayı bozmasın.
                            if cur_tok != tok2 {
                                return;
                            }
                            if st == 2 {
                                println!("FLUX zaman aşımı: şarkı 15 sn içinde başlamadı");
                                me2.app().log.add("ERR", "çalma: şarkı 15 saniye içinde başlamadı");
                                me2.stream_failed(tok2, None, false);
                            }
                        });
                    }
                }
                Err(e) => {
                    let issue = if e.contains("LOGIN_REQUIRED") || e.contains("HTTP Error 401") {
                        Some(StreamIssue::Auth)
                    } else if e.contains("HTTP Error 403") {
                        Some(StreamIssue::Forbidden)
                    } else {
                        None
                    };
                    me.stream_failed(tok, issue, false);
                }
            }
        });
    }

    /// Verilen şarkının akış adresini hemen çöz (dokunma başlarken ısıtma).
    pub fn replay_current(self: &Arc<Self>, pos_ms: i64) {
        let (index, started, state) = {
            let g = self.inner.lock().unwrap();
            (g.index, g.started, g.state)
        };
        if index < 0 || state == 1 || state == 2 {
            return;
        }
        let start = if started { pos_ms.max(0) } else { 0 };
        self.load(index as usize, start);
    }

    pub fn warm(self: &Arc<Self>, id: &str) {
        #[cfg(target_os = "android")]
        if let Some(batch) = id.strip_prefix("visible:") {
            crate::mobile::warm_visible(batch);
            return;
        }
        // Sıraya ekleme çağrısından önce gelen ısıtma: kaydedilen sıradaki
        // bir sonraki parçaları da çöz ki "sonraki" geçişi anında olsun.
        {
            let g = self.inner.lock().unwrap();
            if let Some(pos) = g.items.iter().position(|x| x == id) {
                let ahead: Vec<String> = g.items.iter().skip(pos + 1).take(2).cloned().collect();
                drop(g);
                for nxt in ahead {
                    self.warm_one(&nxt);
                }
            }
        }
        self.warm_one(id);
    }

    fn warm_one(self: &Arc<Self>, id: &str) {
        if !crate::net::online() {
            return;
        }
        // Isıtma dokunma anında gelir; parça henüz kitaplığa yazılmamış olabilir
        // (ör. ana sayfa önerisi). O hâlde kimlikten minimal kayıtla çözümü başlat.
        let s = match self.app.library.get(id) {
            Some(s) => s,
            None => {
                let vid = id.trim_start_matches("yt:").to_string();
                Song::new(id.to_string(), String::new(), String::new(), 0, crate::thumbs::video_thumb(&vid))
            }
        };
        if s.offline() {
            return;
        }
        let high = self.app.prefs.high();
        let vheight = self.app.prefs.video_height();
        if s.is_yt() {
            let vid = s.video_id();
            #[cfg(target_os = "android")]
            let is_video = s.video && self.app.prefs.get("playMusicVideos") == "true";
            #[cfg(not(target_os = "android"))]
            let is_video = s.video || crate::thumbs::is_video_thumb(&s.thumb);
            let t0 = std::time::Instant::now();
            crate::spawn(async move {
                let _ = resolve_yt(&vid, is_video, high, vheight).await;
                println!("FLUX ısıtma: {} ms", t0.elapsed().as_millis());
            });
        } else if s.is_sc() {
            let app = self.app.clone();
            let sc_id = s.sc_id();
            crate::spawn(async move {
                if crate::sc::stream(&app, &sc_id).await.is_err() {
                    if let Ok(vid) = crate::sc::video_for(&app, Some(&s)).await {
                        let _ = crate::ytmusic::audio_url(&vid, high).await;
                    }
                }
            });
        }
    }

    async fn resolve(&self, id: &str, #[cfg(target_os = "android")] play_video: bool) -> Result<ResolvedStream, String> {
        #[cfg(test)]
        if let Some(url) = self.test_stream.lock().unwrap().clone() {
            return Ok(ResolvedStream::audio_only(url));
        }
        let single = |u: String| -> Result<ResolvedStream, String> {
            Ok(ResolvedStream { url: u, audio: None, video: false })
        };
        let s = self
            .app
            .library
            .get(id)
            .ok_or_else(|| "şarkı kitaplıkta yok".to_string())?;
        if let Some(f) = &s.file {
            if Path::new(f).exists() {
                return single(f.clone());
            }
        }
        if !s.is_remote() {
            return Err("dosya bulunamadı".into());
        }
        if !crate::net::online() {
            return Err("çevrimdışı ve indirilmemiş".into());
        }
        if !s.is_sc() {
            #[cfg(target_os = "android")]
            {
                let is_video = play_video && s.video;
                if is_video {
                    let h = self.app.prefs.video_height();
                    if let Some(j) = crate::mobile::resolve_yt_media(&s.video_id(), true, h) {
                        if j == "LOGIN_REQUIRED" { return Err(j); }
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&j) {
                            let url = v
                                .get("url")
                                .and_then(|x| x.as_str())
                                .unwrap_or("")
                                .to_string();
                            if !url.is_empty() {
                                let audio = v
                                    .get("audio")
                                    .and_then(|x| x.as_str())
                                    .filter(|x| !x.is_empty())
                                    .map(|x| x.to_string());
                                return Ok(ResolvedStream {
                                    url,
                                    audio,
                                    video: v.get("video").and_then(|x| x.as_bool()).unwrap_or(false),
                                });
                            }
                        }
                    }
                }
                // `mobile::resolve_yt` doğrudan çağrılırsa önceden çözülen
                // (prefetch) adres önbelleği atlanır; `ytmusic::audio_url`
                // Android'de aynı yolu kullanır ve önbelleği paylaşır.
                return crate::ytmusic::audio_url(&s.video_id(), self.app.prefs.high())
                    .await
                    .map(ResolvedStream::audio_only);
            }
            #[cfg(not(target_os = "android"))]
            {
                // Video bayrağı kitaplıkta eksik olabilir (ör. sıradan/öneriden gelen
                // parça); kapak adresinden de türet, video akışı kaçırılmasın.
                let is_video = s.video || crate::thumbs::is_video_thumb(&s.thumb);
                if is_video {
                    match crate::ytmusic::video_streams(&s.video_id(), self.app.prefs.video_height()).await {
                        Ok((v, a)) => return Ok(ResolvedStream { url: v, audio: a, video: true }),
                        Err(e) if e.contains("LOGIN_REQUIRED") => return Err(e),
                        Err(_) => {
                            self.app.log.add(
                                "WARN",
                                "Video akışı çözülemedi, sesle devam.",
                            );
                        }
                    }
                }
                return crate::ytmusic::audio_url(&s.video_id(), self.app.prefs.high())
                    .await
                    .map(ResolvedStream::audio_only);
            }
        }
        // SoundCloud'da tam çalınamıyorsa (ülke engeli / DRM) aynı şarkı YouTube'dan.
        match crate::sc::stream(&self.app, &s.sc_id()).await {
            Ok(st) => single(st.url),
            Err(_) => {
                let vid = crate::sc::video_for(&self.app, Some(&s)).await?;
                crate::ytmusic::audio_url(&vid, self.app.prefs.high())
                    .await
                    .map(ResolvedStream::audio_only)
            }
        }
    }

    // Bind observations to the load, including adjacent tracks of the same format.
    fn observe_audio(&self, g: &mut Inner) {
        let token = g.load_token;
        self.send_cmd(json!(["unobserve_property", 10 + g.audio_watch]));
        g.audio_watch = token;
        for key in ["current-tracks/audio", "audio-params/samplerate", "audio-bitrate"] {
            self.send_cmd(json!(["observe_property", 10 + token, key]));
        }
    }

    fn on_loaded(self: &Arc<Self>) {
        let mut g = self.inner.lock().unwrap();
        if g.entry.is_none() { return; }
        self.observe_audio(&mut g);
        g.started = true;
        let pending = std::mem::take(&mut g.pending_seek_ms);
        if pending > 0 {
            self.send_cmd(json!(["seek", pending as f64 / 1000.0, "absolute"]));
        }
        g.state = 3;
        g.errors_in_row = 0;
        drop(g);
        self.sync_preload_now();
    }

    /// mpv yalnızca ses akışını çeker; başlayan parçayı YT Music'e açıkça bildir.
    fn report_yt_history(self: &Arc<Self>) {
        if !crate::net::online() || !self.app.account.logged_in() {
            return;
        }
        let (want, token) = {
            let g = self.inner.lock().unwrap();
            (g.want, g.load_token)
        };
        if !want {
            return;
        }
        if self.inner.lock().unwrap().history_reported_token == token {
            return;
        }
        let id = match self.current_id() {
            Some(i) if i.starts_with("yt:") => i,
            _ => return,
        };
        self.inner.lock().unwrap().history_reported_token = token;
        let app = self.app.clone();
        let video_id = id.trim_start_matches("yt:").to_string();
        crate::spawn(async move {
            crate::ytmusic::report_playback(&app, &video_id).await;
        });
    }

    fn on_ended(self: &Arc<Self>) {
        if let Some(id) = self.current_id() {
            if let Some(s) = self.app.library.get(&id) {
                self.app.taste.record_finish(&id, &s.artist);
            }
        }
        let (repeat, index, empty) = {
            let g = self.inner.lock().unwrap();
            (g.repeat, g.index, g.items.is_empty())
        };
        if repeat == 1 {
            self.load(index as usize, 0);
        } else if self.has_next() {
            self.load((index + 1) as usize, 0);
        } else if repeat == 2 && !empty {
            self.load(0, 0);
        } else {
            self.inner.lock().unwrap().state = 4;
            let _ = self.build_snapshot();
            self.kick_suggestions();
        }
    }

    fn stream_failed(self: &Arc<Self>, token: i64, issue: Option<StreamIssue>, exhausted: bool) {
        let mut g = self.inner.lock().unwrap();
        if token != g.load_token || self.stopped.load(Ordering::SeqCst) { return; }
        let Some(id) = g.items.get(g.index as usize).cloned() else { return };
        let remote = self.app.library.get(&id).filter(|s| s.is_remote() && !s.offline());
        if let Some(song) = &remote {
            if song.is_yt() {
                crate::ytmusic::forget_audio(&song.video_id());
            } else {
                let sc = song.sc_id();
                crate::sc::forget_stream(&sc);
                if let Some(vid) = self.app.sc.yt_map.lock().unwrap().get(&sc) {
                    crate::ytmusic::forget_audio(vid);
                }
            }
        }
        // Some mpv builds omit the HTTP status (e.g. 416). Never infer a
        // specific code or skip a remote track after an unsuccessful refresh.
        g.issue = issue.or(g.issue);
        let network_candidate = remote.is_some() && !exhausted
            && matches!(g.issue, None | Some(StreamIssue::Unavailable));
        let online = crate::net::online();
        #[cfg(not(target_os = "android"))]
        if g.entry.is_some() && remote.is_some() && g.issue.is_none() {
            g.issue = Some(StreamIssue::Unavailable);
        }
        g.entry = None;
        g.started = false;
        g.advance_load();
        let next_token = g.load_token;
        if !g.want {
            g.state = 1;
            return;
        }
        if remote.is_some() && !g.retried && !exhausted && g.issue != Some(StreamIssue::Auth)
            && online
        {
            g.retried = true;
            g.state = 2;
            g.pending_seek_ms = self.position_ms().max(0);
            if g.history_reported_token == token { g.history_reported_token = next_token; }
            drop(g);
            let me = self.clone();
            crate::spawn(async move {
                if cfg!(not(target_os = "android")) && issue.is_none() {
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                }
                {
                    let mut g = me.inner.lock().unwrap();
                    if g.load_token != next_token || g.items.get(g.index as usize) != Some(&id) { return; }
                    if !g.want { g.state = 1; return; }
                }
                me.start_stream(id, next_token);
            });
            return;
        }
        if network_candidate {
            if g.history_reported_token == token { g.history_reported_token = next_token; }
            g.state = 5;
            g.issue = Some(if online { StreamIssue::Unavailable } else { StreamIssue::Offline });
            drop(g);
            self.watch_network(next_token);
            return;
        }
        if cfg!(target_os = "android") || g.issue.is_some() {
            g.want = false;
            g.state = 5;
            return;
        }
        drop(g);
        #[cfg(not(target_os = "android"))]
        {
        let (errs, next, skip_offline) = {
            let mut g = self.inner.lock().unwrap();
            g.errors_in_row += 1;
            (
                g.errors_in_row,
                g.index + 1 < g.items.len() as i64,
                self.app.prefs.skip_offline(),
            )
        };
        if errs < self.inner.lock().unwrap().items.len() as i32 && next && skip_offline {
            let index = self.inner.lock().unwrap().index;
            self.load((index + 1) as usize, 0);
        } else {
            let mut g = self.inner.lock().unwrap();
            g.errors_in_row = 0;
            g.state = 1;
            g.started = false;
            g.want = false;
        }
        }
    }

    // --- kontroller (köprüden) ---

    pub fn play(self: &Arc<Self>) {
        let (index, state, started) = {
            let mut g = self.inner.lock().unwrap();
            if g.items.is_empty() || g.issue == Some(StreamIssue::Engine) {
                return;
            }
            g.want = true;
            if g.index < 0 {
                g.index = 0;
            }
            (g.index, g.state, g.started)
        };
        // Motor boşsa (uygulama kapanıp açıldı, sıra geri yüklendi) yalnız
        // "duraklatmayı kaldır" göndermek hiçbir şey çalmıyordu: akış yeniden çözülür.
        if !started || state == 1 || state == 4 {
            // Kaldığı saniyeden devam et (parça bittiyse baştan).
            let start = if state == 4 {
                0
            } else {
                self.pos_ms.load(Ordering::SeqCst).max(0)
            };
            self.load(index as usize, start);
        } else {
            #[cfg(not(target_os = "android"))]
            self.inner.lock().unwrap().resume_deck();
            self.send_cmd(json!(["set_property", "pause", false]));
        }
    }

    pub fn pause(&self) {
        let mut g = self.inner.lock().unwrap();
        if g.state == 5 && g.want {
            g.state = 1;
            g.issue = None;
        }
        g.want = false;
        #[cfg(not(target_os = "android"))]
        g.deck_command(json!(["set_property", "pause", true]));
        #[cfg(target_os = "android")]
        drop(g);
        self.send_cmd(json!(["set_property", "pause", true]));
    }

    pub fn toggle(self: &Arc<Self>) {
        let (want, state) = {
            let g = self.inner.lock().unwrap();
            (g.want, g.state)
        };
        if want && state != 4 {
            self.pause();
        } else {
            self.play();
        }
    }

    pub fn next(self: &Arc<Self>) {
        let (next, repeat, empty, index) = {
            let g = self.inner.lock().unwrap();
            (
                g.index + 1 < g.items.len() as i64,
                g.repeat,
                g.items.is_empty(),
                g.index,
            )
        };
        if next {
            self.inner.lock().unwrap().want = true;
            self.load((index + 1) as usize, 0);
        } else if repeat == 2 && !empty {
            self.inner.lock().unwrap().want = true;
            self.load(0, 0);
        }
    }

    pub fn prev(self: &Arc<Self>) {
        let (pos, index) = {
            let g = self.inner.lock().unwrap();
            (self.pos_ms.load(Ordering::SeqCst), g.index)
        };
        if pos > 3000 || index <= 0 {
            self.seek(0);
        } else {
            self.load((index - 1) as usize, 0);
        }
    }

    pub fn seek(&self, ms: i64) {
        let mut g = self.inner.lock().unwrap();
        #[cfg(not(target_os = "android"))]
        self.cancel_mix(&mut g);
        g.mix_attempted = false;
        self.pos_ms.store(ms, Ordering::SeqCst);
        let state = g.state;
        if state == 3 || state == 2 {
            #[cfg(target_os = "android")]
            drop(g);
            self.send_cmd(json!(["seek", ms as f64 / 1000.0, "absolute"]));
        } else {
            g.pending_seek_ms = ms;
        }
    }

    pub fn jump(self: &Arc<Self>, i: i64) {
        let ok = {
            let mut g = self.inner.lock().unwrap();
            if i >= 0 && (i as usize) < g.items.len() {
                g.want = true;
                true
            } else {
                false
            }
        };
        if ok {
            self.load(i as usize, 0);
        }
    }

    pub fn set_volume(&self, v: i32) {
        let mut g = self.inner.lock().unwrap();
        g.volume = v;
        #[cfg(not(target_os = "android"))]
        self.mix_volume(&g);
        #[cfg(target_os = "android")]
        { drop(g); self.send_cmd(json!(["set_property", "volume", v])); }
    }

    pub fn cycle_repeat(self: &Arc<Self>) {
        let r = {
            let mut g = self.inner.lock().unwrap();
            g.repeat = match g.repeat {
                0 => 2,
                2 => 1,
                _ => 0,
            };
            g.repeat
        };
        let _ = r;
        self.sync_preload_now();
        self.save();
        self.kick_suggestions();
    }

    /// mode: replace | shuffle | now | next | end | suggest (Android'deki doEnqueue ile aynı).
    pub fn enqueue(self: &Arc<Self>, ids: Vec<String>, mode: &str, start: i64) {
        if ids.is_empty() {
            return;
        }
        match mode {
            "replace" | "shuffle" => {
                let order = (mode == "shuffle" && ids.len() > 1)
                    .then(|| self.shuffle_order(&ids));
                let list = match &order {
                    Some(rows) => rows.iter().map(|&i| ids[i].clone()).collect(),
                    None => ids,
                };
                {
                    let mut g = self.inner.lock().unwrap();
                    // Invalidate recovery before changed() can yield to an old callback.
                    g.advance_load();
                    g.state = 1;
                    g.entry = None;
                    g.items = list;
                    g.original = order;
                    g.next_adds = 0;
                    g.want = true;
                }
                self.changed();
                let idx = if mode == "shuffle" {
                    0
                } else {
                    let n = self.inner.lock().unwrap().items.len() as i64;
                    start.clamp(0, (n - 1).max(0))
                };
                self.load(idx as usize, 0);
            }
            "now" => {
                let count = self.inner.lock().unwrap().items.len();
                if count == 0 {
                    {
                        let mut g = self.inner.lock().unwrap();
                        g.append_items(ids);
                        g.want = true;
                    }
                    self.changed();
                    self.load(0, 0);
                } else {
                    let at = {
                        let mut g = self.inner.lock().unwrap();
                        if g.state == 5 {
                            g.advance_load();
                            g.state = 1;
                        }
                        let cur = g.index.max(0) as usize;
                        let at = (cur + 1).min(g.items.len());
                        g.insert_items(at, ids, false);
                        g.want = true;
                        at
                    };
                    self.changed();
                    self.load(at, 0);
                }
            }
            "next" => {
                let count = self.inner.lock().unwrap().items.len();
                if count == 0 {
                    {
                        let mut g = self.inner.lock().unwrap();
                        g.next_adds = ids.len() as i64 - 1;
                        g.append_items(ids);
                        g.index = 0;
                    }
                    self.changed();
                } else {
                    {
                        let mut g = self.inner.lock().unwrap();
                        let cur = g.index.max(0) as i64;
                        let at = (cur + 1 + g.next_adds).min(count as i64) as usize;
                        g.next_adds += ids.len() as i64;
                        g.insert_items(at, ids, false);
                    }
                    self.changed();
                }
            }
            _ => {
                // end, suggest
                {
                    let mut g = self.inner.lock().unwrap();
                    g.append_items(ids);
                    if count_zero(&g) {
                        g.index = 0;
                    }
                }
                self.changed();
            }
        }
    }

    pub fn move_item(self: &Arc<Self>, from: i64, to: i64) {
        {
            let mut g = self.inner.lock().unwrap();
            let n = g.items.len() as i64;
            if from < 0 || to < 0 || from >= n || to >= n {
                return;
            }
            if from == to { return; }
            let it = g.remove_item(from as usize);
            g.insert_items(to as usize, vec![it], to == n - 1);
            g.next_adds = 0;
            let index = g.index;
            g.index = if from == index {
                to
            } else if from < index && to >= index {
                index - 1
            } else if from > index && to <= index {
                index + 1
            } else {
                index
            };
        }
        self.changed();
    }

    pub fn remove(self: &Arc<Self>, i: i64) {
        enum Act {
            Clear,
            Load(usize),
            Changed,
        }
        let act = {
            let mut g = self.inner.lock().unwrap();
            if i < 0 || i as usize >= g.items.len() {
                return;
            }
            let iu = i as usize;
            g.remove_item(iu);
            if i < g.index {
                g.index -= 1;
                Act::Changed
            } else if i == g.index {
                g.advance_load();
                g.entry = None;
                g.state = 1;
                if g.items.is_empty() {
                    Act::Clear
                } else {
                    Act::Load((iu).min(g.items.len() - 1))
                }
            } else {
                Act::Changed
            }
        };
        match act {
            Act::Clear => self.clear(),
            Act::Load(at) => {
                self.changed();
                self.load(at, 0);
            }
            Act::Changed => self.changed(),
        }
    }

    pub fn clear_upcoming(self: &Arc<Self>) {
        let changed = {
            let mut g = self.inner.lock().unwrap();
            if g.index + 1 < g.items.len() as i64 {
                let from = (g.index + 1) as usize;
                g.items.truncate(from);
                if let Some(order) = &mut g.original { order.truncate(from); }
                g.next_adds = 0;
                true
            } else {
                false
            }
        };
        if changed {
            self.changed();
        }
    }

    pub fn clear(self: &Arc<Self>) {
        self.auto_ids.lock().unwrap().clear();
        {
            let mut g = self.inner.lock().unwrap();
            g.advance_load();
            self.send_cmd(json!(["stop"]));
            g.items.clear();
            g.original = None;
            g.next_adds = 0;
            g.entry = None;
            g.index = -1;
            g.state = 1;
            g.want = false;
        }
        self.pos_ms.store(0, Ordering::SeqCst);
        self.dur_ms.store(0, Ordering::SeqCst);
        self.changed();
    }

    /// Akıllı karıştırma: yakın zamanda çalınanları (oynatma geçmişi + son
    /// çalınanlar) arkaya at, aynı sanatçıyı art arda koyma. Kütüphane ve
    /// çalma listesi dışına çıkılmaz; yalnız verilen sıra karıştırılır.
    fn shuffle_order(&self, ids: &[String]) -> Vec<usize> {
        use rand::seq::SliceRandom;
        if ids.len() < 3 || self.app.prefs.get("smartShuffle") == "false" {
            let mut v: Vec<_> = (0..ids.len()).collect();
            v.shuffle(&mut rand::thread_rng());
            return v;
        }
        let now = crate::util::now_ms();
        let recent: Vec<String> = self
            .app
            .history
            .recent(50)
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter_map(|o| {
                let at = o.get("at").and_then(|x| x.as_i64()).unwrap_or(0);
                if now - at < 7 * 86_400_000 {
                    o.get("id").and_then(|x| x.as_str()).map(|s| s.to_string())
                } else {
                    None
                }
            })
            .collect();
        let mut fresh: Vec<usize> = Vec::new();
        let mut stale: Vec<usize> = Vec::new();
        for (i, id) in ids.iter().enumerate() {
            if recent.iter().any(|r| r == id) {
                stale.push(i);
            } else {
                fresh.push(i);
            }
        }
        let mut rng = rand::thread_rng();
        fresh.shuffle(&mut rng);
        stale.shuffle(&mut rng);
        // Aynı sanatçı art arda gelmesin: ardışık eşleşmeleri bir sonrakilerle değiştir.
        let artist_of = |i: &usize| -> String {
            self.app.library.get(&ids[*i]).map(|s| s.artist.to_lowercase()).unwrap_or_default()
        };
        let mut out: Vec<usize> = Vec::with_capacity(ids.len());
        for id in fresh.into_iter().chain(stale) {
            if let Some(last) = out.last() {
                if !artist_of(&id).is_empty() && artist_of(&id) == artist_of(last) {
                    // Arkadaki farklı sanatçılıyı öne al
                    if let Some(pos) = out.iter().position(|x| artist_of(x) != artist_of(last)) {
                        let alt = out.remove(pos);
                        out.push(id);
                        out.insert(pos, alt);
                        continue;
                    }
                }
            }
            out.push(id);
        }
        out
    }

    pub fn shuffle_upcoming(self: &Arc<Self>) {
        let (index, items) = {
            let mut g = self.inner.lock().unwrap();
            if g.restore_order() {
                drop(g);
                self.changed();
                return;
            }
            if g.items.len().saturating_sub((g.index + 1).max(0) as usize) < 2 {
                return;
            }
            (g.index, g.items.clone())
        };
        // History and library lookups must stay outside the player lock.
        let from = (index + 1).max(0) as usize;
        let tail = self.shuffle_order(&items[from..]);
        {
            let mut g = self.inner.lock().unwrap();
            if g.index != index || g.items != items || g.original.is_some() {
                return;
            }
            let order: Vec<_> = (0..from).chain(tail.into_iter().map(|i| from + i)).collect();
            g.items = order.iter().map(|&i| items[i].clone()).collect();
            g.original = Some(order);
            g.next_adds = 0;
        }
        self.changed();
    }

    // --- durum, kayıt ---

    fn changed(self: &Arc<Self>) {
        self.qrev.fetch_add(1, Ordering::SeqCst);
        let ids = self.inner.lock().unwrap().items.clone();
        *self.queue_ids.lock().unwrap() = ids;
        self.sync_preload_now();
        self.save();
        self.kick_suggestions();
    }

    // One job per active load. Keep completed jobs as a deduplication marker
    // until the successor changes, including across ticks and tail edits.
    fn sync_preload_now(self: &Arc<Self>) {
        let mut g = self.inner.lock().unwrap();
        #[cfg(not(target_os = "android"))]
        if g.successor_changed() {
            self.cancel_mix(&mut g);
            g.mix_attempted = false;
        }
        let next = g.upcoming().filter(|_| g.started && g.state == 3
            && !self.stopped.load(Ordering::SeqCst));
        if g.preparation.as_ref().map(|job| &job.id) == next.map(|i| &g.items[i]) {
            return;
        }
        g.cancel_preparation();
        let Some(i) = next else { return };
        if !crate::net::online() { return; }
        let id = g.items[i].clone();
        let Some(song) = self.app.library.get(&id) else { return };
        if !song.is_remote() || song.offline() { return; }
        #[cfg(target_os = "android")]
        if song.video && self.app.prefs.get("playMusicVideos") == "true" { return; }

        let me = self.clone();
        let task = crate::RT.get().unwrap().spawn(async move {
            #[cfg(not(target_os = "android"))]
            let _ = me.resolve(&song.id).await;
            #[cfg(target_os = "android")]
            if let Ok(stream) = me.resolve(&song.id, false).await {
                // Serialize validation and JNI dispatch with queue updates. A
                // blocking resolver may finish after A → B → A or a new load.
                let g = me.inner.lock().unwrap();
                if !g.preparation.as_ref().is_some_and(|job| job.task.id() == tokio::task::id())
                    || !g.upcoming().is_some_and(|i| g.items[i] == song.id)
                    || stream.video || stream.url.is_empty() { return; }
                crate::mobile::command(&json!({
                    "cmd": "preload", "load": g.load_token + 1, "id": song.id,
                    "url": stream.url, "title": song.title, "artist": song.artist,
                    "art": song.thumb, "durMs": song.duration_sec * 1000,
                    "audio": "", "video": false
                }));
            }
        });
        g.preparation = Some(Preparation { id, task: task.abort_handle() });
    }

    fn kick_suggestions(self: &Arc<Self>) {
        let me = self.clone();
        crate::spawn(async move {
            me.suggestions.on_queue_changed();
        });
    }

    fn save(&self) {
        let (ids, index, repeat, volume, original) = {
            let g = self.inner.lock().unwrap();
            (g.items.clone(), g.index, g.repeat, g.volume, g.original.clone())
        };
        let pos = self.pos_ms.load(Ordering::SeqCst).max(0);
        let o = json!({
            "ids": ids, "original": original, "index": index, "pos": pos, "repeat": repeat, "volume": volume,
        });
        write_atomic(&self.queue_file, o.to_string().as_bytes());
    }

    fn restore(self: &Arc<Self>) {
        let txt = match std::fs::read_to_string(&self.queue_file) {
            Ok(t) => t,
            Err(_) => return,
        };
        let o: Value = match serde_json::from_str(&txt) {
            Ok(v) => v,
            Err(_) => return,
        };
        let ids = match o.get("ids").and_then(|x| x.as_array()) {
            Some(a) => a.clone(),
            None => return,
        };
        let mut original = o.get("original")
            .and_then(|v| serde_json::from_value::<Vec<usize>>(v.clone()).ok())
            .filter(|rows| rows.len() == ids.len()
                && rows.iter().all(|&r| r < usize::MAX / 2)
                && rows.iter().collect::<HashSet<_>>().len() == rows.len());
        let mut idx = o.get("index").and_then(|x| x.as_i64()).unwrap_or(0);
        let saved_index = idx;
        let mut items: Vec<String> = Vec::new();
        for (i, it) in ids.iter().enumerate() {
            let id = match it.as_str() {
                Some(s) => s,
                None => continue,
            };
            if self.app.library.get(id).is_none() {
                if (i as i64) < saved_index {
                    idx -= 1;
                }
                continue;
            }
            if let Some(rows) = &mut original { rows[items.len()] = rows[i]; }
            items.push(id.to_string());
        }
        if items.is_empty() {
            return;
        }
        let n = items.len() as i64;
        let pos = o.get("pos").and_then(|x| x.as_i64()).unwrap_or(0);
        let repeat = o.get("repeat").and_then(|x| x.as_i64()).unwrap_or(0) as i32;
        let volume = o.get("volume").and_then(|x| x.as_i64()).unwrap_or(100) as i32;
        {
            let mut g = self.inner.lock().unwrap();
            if let Some(rows) = &mut original { rows.truncate(items.len()); }
            g.original = original;
            g.items = items;
            g.index = idx.clamp(0, n - 1);
            g.started = false;
            g.repeat = repeat;
            g.volume = volume;
        }
        self.pos_ms.store(pos.max(0), Ordering::SeqCst);
        self.qrev.fetch_add(1, Ordering::SeqCst);
        let ids = self.inner.lock().unwrap().items.clone();
        #[cfg(target_os = "android")]
        if let Some(id) = ids.get(idx.clamp(0, n - 1) as usize) {
            if let Some(song) = self.app.library.get(id) {
                if song.is_yt() && !song.offline() && crate::net::online() {
                    if song.video && self.app.prefs.get("playMusicVideos") == "true" {
                        self.warm_one(id);
                    } else {
                        let vid = song.video_id();
                        crate::spawn(async move {
                            let _ = tokio::task::spawn_blocking(move || crate::mobile::warm_restored(&vid)).await;
                        });
                    }
                }
            }
        }
        *self.queue_ids.lock().unwrap() = ids;
        self.app
            .log
            .add("SYS", &format!("sıra geri yüklendi: {n} şarkı"));
    }
}

fn count_zero(g: &Inner) -> bool {
    g.items.len() == 0
}

/// Yetim kalmış mpv sürecini kapat (yalnızca gerçekten mpv ise).
fn kill_if_mpv(pid: u32) {
    if cfg!(windows) {
        let filter = format!("PID eq {pid}");
        let mut tl = std::process::Command::new("tasklist");
        tl.args(["/FI", &filter, "/FO", "CSV", "/NH"]);
        crate::util::hide_console(&mut tl);
        let out = tl.output();
        let is_mpv = out
            .ok()
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .to_lowercase()
                    .contains("mpv")
            })
            .unwrap_or(false);
        if is_mpv {
            let mut tk = std::process::Command::new("taskkill");
            tk.args(["/PID", &pid.to_string(), "/T", "/F"]);
            crate::util::hide_console(&mut tk);
            let _ = tk.output();
        }
    } else {
        let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        let text = String::from_utf8_lossy(&cmdline);
        if text.contains("mpv") {
            let _ = std::process::Command::new("kill")
                .args(["-9", &pid.to_string()])
                .output();
        }
    }
}

/// Oturum kurulduktan sonra öneri motoruna geri bağlan.
pub fn wire(player: &Arc<MpvPlayer>) {
    player.suggestions.set_player(Arc::downgrade(player));
    let _: Weak<MpvPlayer> = Arc::downgrade(player);
}

/// Win32: mpv video penceresini bulma, sahiplendirme ve konumlandırma.
#[cfg(windows)]
mod win {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowLongPtrW, GetWindowThreadProcessId, IsWindow, IsWindowVisible, SetParent, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_EXSTYLE,
        SET_WINDOW_POS_FLAGS, SWP_NOACTIVATE, SWP_NOCOPYBITS, SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE,
        WS_EX_TOOLWINDOW,
    };

    fn h(raw: isize) -> HWND {
        raw as HWND
    }

    pub fn is_window(raw: isize) -> bool {
        unsafe { IsWindow(h(raw)) != 0 }
    }

    struct Search {
        pid: u32,
        skip: isize,
        found: isize,
    }

    unsafe extern "system" fn cb(win: HWND, lp: LPARAM) -> i32 {
        let s = &mut *(lp as *mut Search);
        let mut pid = 0u32;
        GetWindowThreadProcessId(win, &mut pid);
        if pid == s.pid && win as isize != s.skip && IsWindowVisible(win) != 0 {
            s.found = win as isize;
            return 0;
        }
        1
    }

    /// mpv sürecine ait görünür üst düzey pencereyi bul.
    pub fn find_window(pid: u32) -> isize {
        let skip = super::APP_HWND.load(std::sync::atomic::Ordering::SeqCst);
        let mut s = Search { pid, skip, found: 0 };
        unsafe {
            EnumWindows(Some(cb), &mut s as *mut Search as LPARAM);
        }
        s.found
    }

    /// Pencereyi uygulama penceresinin gerçek alt penceresi (child) yap.
    /// Böylece Windows pencere taşınırken/boyutlanırken alt pencereyi
    /// otomatik olarak takip eder ve kırpma (clipping) uygular; bizim
    /// SetWindowPos ile kovalamamıza gerek kalmaz.
    pub fn adopt(raw: isize, owner: isize) {
        if raw == 0 || owner == 0 {
            return;
        }
        unsafe {
            let w = h(raw);
            SetParent(w, h(owner));
            let ex = GetWindowLongPtrW(w, GWL_EXSTYLE);
            SetWindowLongPtrW(w, GWL_EXSTYLE, ex | WS_EX_TOOLWINDOW as isize);
        }
    }

    pub fn place(raw: isize, x: i32, y: i32, w: i32, hgt: i32) {
        let flags: SET_WINDOW_POS_FLAGS = SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOCOPYBITS;
        unsafe {
            SetWindowPos(h(raw), std::ptr::null_mut(), x, y, w, hgt, flags);
        }
    }

    pub fn show(raw: isize, visible: bool) {
        unsafe {
            ShowWindow(h(raw), if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }
}

#[cfg(test)]
mod recovery_tests {
    use super::*;

    fn queue_fixture(name: &str) -> Arc<MpvPlayer> {
        crate::RT.get_or_init(|| tokio::runtime::Runtime::new().unwrap());
        let data = std::env::temp_dir().join(format!("flux-{name}-{}-{}", std::process::id(), crate::util::now_ms()));
        std::fs::create_dir(&data).unwrap();
        Arc::new(MpvPlayer::new(Arc::new(App::new(data)), String::new()))
    }

    #[test]
    fn shuffle_round_trip_keeps_current_occurrence_and_edits_across_restore() {
        let p = queue_fixture("shuffle");
        for id in ["a", "b", "c", "x", "y", "z"] {
            p.app.library.upsert(Song::from_json(&json!({"id": id})).unwrap());
        }
        {
            let mut g = p.inner.lock().unwrap();
            g.items = ["a", "c", "a", "b"].map(String::from).to_vec();
            g.original = Some(vec![0, 3, 2, 1]);
            g.index = 2;
        }
        p.pos_ms.store(4312, Ordering::SeqCst);
        p.enqueue(vec!["x".into()], "next", 0);
        p.enqueue(vec!["y".into()], "next", 0);
        p.enqueue(vec!["z".into()], "end", 0);
        p.remove(1);
        let restored = Arc::new(MpvPlayer::new(p.app.clone(), String::new()));
        restored.restore();
        assert_eq!(restored.build_snapshot()["shuffled"], true);
        restored.shuffle_upcoming();
        assert_eq!(restored.ids(), ["a", "b", "a", "x", "y", "z"]);
        let state = restored.build_snapshot();
        assert_eq!(state["index"], 2);
        assert_eq!(state["pos"], 4312);
        assert_eq!(state["shuffled"], false);
    }

    #[test]
    fn shuffle_moves_and_removes_occurrences_without_reloading_the_last_track() {
        let p = queue_fixture("moves");
        {
            let mut g = p.inner.lock().unwrap();
            g.items = ["a", "c", "b", "a"].map(String::from).to_vec();
            g.original = Some(vec![0, 3, 1, 2]);
            g.index = 3;
            g.load_token = 42;
            g.want = true;
        }
        p.move_item(1, 0);
        p.remove(1);
        p.shuffle_upcoming();
        let g = p.inner.lock().unwrap();
        assert_eq!(g.items, ["c", "b", "a"]);
        assert_eq!(g.index, 2);
        assert_eq!(g.load_token, 42);
        assert!(g.want);
    }

    #[test]
    fn shuffle_preserves_prefix_and_can_be_disabled_after_clearing_tail() {
        let p = queue_fixture("tail");
        let ids = ["a", "b", "b", "c", "d"].map(String::from).to_vec();
        p.enqueue(ids.clone(), "end", 0);
        p.inner.lock().unwrap().index = 1;
        for smart in ["true", "false"] {
            p.app.prefs.set("smartShuffle", smart);
            p.shuffle_upcoming();
            assert_eq!(&p.ids()[..2], &ids[..2]);
            assert!(p.inner.lock().unwrap().original.is_some());
            p.shuffle_upcoming();
            assert_eq!(p.ids(), ids);
        }
        p.shuffle_upcoming();
        p.clear_upcoming();
        p.shuffle_upcoming();
        assert_eq!(p.ids(), ["a", "b"]);
        assert!(p.inner.lock().unwrap().original.is_none());
    }

    #[test]
    fn mpv_status_is_not_guessed_from_urls_or_unrelated_numbers() {
        assert_eq!(StreamIssue::mpv("HTTP error 403\n"), Some(StreamIssue::Forbidden));
        assert_eq!(StreamIssue::mpv("HTTP/1.1 410 Gone"), Some(StreamIssue::Expired));
        assert_eq!(StreamIssue::mpv("HTTP error 416"), Some(StreamIssue::Range));
        assert_eq!(StreamIssue::mpv("HTTP error 401"), Some(StreamIssue::Auth));
        assert_eq!(StreamIssue::mpv("failed /403?expire=410"), None);
        assert_eq!(StreamIssue::mpv("HTTP error 503"), None);
    }

    #[test]
    fn next_preparation_cancels_pending_work_and_respects_repeat() {
        let data = std::env::temp_dir().join(format!("flux-prep-{}-{}", std::process::id(), crate::util::now_ms()));
        std::fs::create_dir(&data).unwrap();
        let p = Arc::new(MpvPlayer::new(Arc::new(App::new(data)), String::new()));
        let rt = crate::RT.get_or_init(|| tokio::runtime::Runtime::new().unwrap());
        let pending = rt.spawn(std::future::pending::<()>());
        {
            let mut g = p.inner.lock().unwrap();
            g.items = vec!["local:a".into(), "yt:b".into(), "local:c".into()];
            g.index = 0;
            g.started = true;
            g.state = 3;
            g.preparation = Some(Preparation { id: "yt:b".into(), task: pending.abort_handle() });
        }
        p.enqueue(vec!["local:d".into()], "end", 0);
        assert_eq!(p.inner.lock().unwrap().preparation.as_ref().unwrap().task.id(), pending.id());
        p.move_item(2, 1);
        assert!(rt.block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(2), pending).await.unwrap()
        }).unwrap_err().is_cancelled());
        let mut g = p.inner.lock().unwrap();
        assert!(g.preparation.is_none());
        assert_eq!(g.upcoming(), Some(1));
        g.repeat = 1;
        assert_eq!(g.upcoming(), None);
        g.index = 3;
        g.repeat = 0;
        assert_eq!(g.upcoming(), None);
        g.repeat = 2;
        assert_eq!(g.upcoming(), Some(0));
    }

    #[test]
    fn media3_advance_checks_load_and_duplicate_position() {
        let data = std::env::temp_dir().join(format!("flux-auto-{}-{}", std::process::id(), crate::util::now_ms()));
        std::fs::create_dir(&data).unwrap();
        let p = Arc::new(MpvPlayer::new(Arc::new(App::new(data)), String::new()));
        crate::RT.get_or_init(|| tokio::runtime::Runtime::new().unwrap());
        {
            let mut g = p.inner.lock().unwrap();
            g.items = vec!["local:a".into(), "local:b".into(), "local:a".into()];
            g.index = 1;
            g.load_token = 7;
        }
        p.mobile_advanced("local:a", 7);
        assert_eq!(p.inner.lock().unwrap().index, 1);
        p.mobile_advanced("local:a", 8);
        assert_eq!(p.inner.lock().unwrap().index, 2);
        p.mobile_advanced("local:b", 9);
        assert!(p.ended());
        assert_eq!(p.inner.lock().unwrap().index, 2);
    }

    #[test]
    fn media3_stale_events_and_ready_do_not_reset_retry_budget() {
        let data = std::env::temp_dir().join(format!("flux-e02-{}-{}", std::process::id(), crate::util::now_ms()));
        std::fs::create_dir(&data).unwrap();
        let player = Arc::new(MpvPlayer::new(Arc::new(App::new(data)), String::new()));
        let id = "yt:fixture".to_string();
        player.app.library.upsert(Song::new(id.clone(), "test".into(), String::new(), 10, String::new()));
        let queue = vec![id, "local:next".into()];
        {
            let mut g = player.inner.lock().unwrap();
            g.items = queue.clone();
            g.index = 0;
            g.load_token = 20;
            g.want = true;
            g.retried = true;
        }
        player.mobile_ready(1000, 10000);
        player.mobile_error(19, 403, false, 50, true);
        assert_eq!(player.position_ms(), 1000);
        player.mobile_error(20, 403, true, 1750, true);
        assert_eq!(player.position_ms(), 1750);
        assert_eq!(player.build_snapshot()["streamError"], StreamIssue::Expired.message());
        {
            let mut g = player.inner.lock().unwrap();
            assert_eq!(g.items, queue);
            assert_eq!(g.index, 0);
            assert_eq!(g.state, 5);
            assert!(!g.want);
            g.want = true;
            g.retried = false;
            g.load_token = 22;
        }
        player.mobile_error(22, 401, true, 0, true);
        assert_eq!(player.build_snapshot()["streamError"], StreamIssue::Auth.message());
        assert_eq!(player.position_ms(), 1750);
    }

    #[test]
    fn network_return_only_consumes_the_waiting_load_once() {
        let data = std::env::temp_dir().join(format!("flux-net-{}-{}", std::process::id(), crate::util::now_ms()));
        std::fs::create_dir(&data).unwrap();
        let p = Arc::new(MpvPlayer::new(Arc::new(App::new(data)), String::new()));
        crate::RT.get_or_init(|| tokio::runtime::Runtime::new().unwrap());
        *p.test_stream.lock().unwrap() = Some("test".into());
        let arm = |token| {
            let mut g = p.inner.lock().unwrap();
            g.items = vec!["yt:test".into()];
            g.index = 0;
            g.state = 5;
            g.want = true;
            g.load_token = token;
            g.issue = Some(StreamIssue::Unavailable);
        };
        arm(1);
        assert!(!p.network_result(1, true));
        assert!(!p.inner.lock().unwrap().want);
        arm(2);
        assert!(p.network_result(2, false));
        p.pause();
        assert!(!p.network_result(2, true));
        assert_eq!(p.inner.lock().unwrap().state, 1);
        arm(3);
        assert!(p.network_result(3, false));
        arm(4);
        assert!(p.network_result(4, false));
        assert!(!p.network_result(3, true));
        assert!(p.waiting(4));
        p.pos_ms.store(4200, Ordering::SeqCst);
        assert!(!p.network_result(4, true));
        assert!(!p.network_result(4, true));
        {
            let g = p.inner.lock().unwrap();
            assert_eq!((g.state, g.load_token, g.pending_seek_ms), (2, 5, 4200));
        }
        arm(6);
        assert!(p.network_result(6, false));
        p.stopped.store(true, Ordering::SeqCst);
        assert!(!p.network_result(6, true));
        assert_eq!(p.inner.lock().unwrap().state, 5);
    }

    #[cfg(windows)]
    fn silent_wav(player: &MpvPlayer) {
        let wav = player.app.data_dir.join("silent.wav");
        let mut bytes = b"RIFF\x24\x71\x02\x00WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\0\x71\x02\0".to_vec();
        bytes.resize(160044, 0);
        std::fs::write(wav, bytes).unwrap();
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires bundled mpv, null output and isolated profile"]
    fn real_mpv_crossfade() {
        use std::time::{Duration, Instant};
        fn until(check: impl Fn() -> bool) {
            let deadline = Instant::now() + Duration::from_secs(6);
            while !check() {
                assert!(Instant::now() < deadline, "crossfade timed out");
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        let data = PathBuf::from(std::env::var("FLUX_TEST_DATA").unwrap());
        assert!(data.read_dir().unwrap().next().is_none());
        assert!(std::env::var("FLUX_MPV_ARGS").unwrap().contains("--ao=null"));
        let app = Arc::new(App::new(data));
        assert!(!app.account.logged_in() && !app.sc.logged_in());
        assert_eq!(app.prefs.get("crossfadeSecs"), "0");
        let p = Arc::new(MpvPlayer::new(app, format!(r"\\.\pipe\flux-e15-{}", std::process::id())));
        let rt = crate::RT.get_or_init(|| tokio::runtime::Runtime::new().unwrap());
        rt.block_on(p.start()).unwrap();
        silent_wav(&p);
        let ids = ["local:a", "local:b", "local:c"].map(String::from);
        for id in &ids {
            let mut s = Song::new(id.clone(), id.clone(), String::new(), 10, String::new());
            s.file = Some(p.app.data_dir.join("silent.wav").to_string_lossy().into_owned());
            p.app.library.upsert(s);
        }
        p.enqueue(ids.to_vec(), "replace", 0);
        until(|| p.is_playing() && p.build_snapshot()["audio"]["hz"] == 8000);
        let pid = || p.mpv_pid.load(Ordering::SeqCst);
        let first = pid();
        p.seek(6800);
        until(|| p.position_ms() > 7000);
        assert!(p.inner.lock().unwrap().fade.is_none());
        p.app.prefs.set("crossfadeSecs", "4");
        p.apply_audio_prefs();
        until(|| p.inner.lock().unwrap().fade.is_some());
        p.seek(500);
        until(|| p.position_ms() < 2000 && p.inner.lock().unwrap().fade.is_none());
        p.set_volume(55);
        for next in &ids[1..] {
            let previous = pid();
            p.seek(7900);
            until(|| p.current_id().as_ref() == Some(next));
            assert_ne!(pid(), previous);
            assert_ne!(pid(), first);
            assert!((1000..3000).contains(&p.position_ms()));
            until(|| p.build_snapshot()["audio"]["hz"] == 8000);
            assert_eq!(p.build_snapshot()["volume"], 55);
            assert!(p.is_playing());
        }
        p.stop();
        assert_eq!(pid(), 0);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires bundled mpv and isolated profile"]
    fn real_mpv_next() {
        use axum::{routing::get, Router};
        use std::time::{Duration, Instant};
        let data = Path::new(&std::env::var("FLUX_TEST_DATA").unwrap()).to_owned();
        assert!(data.read_dir().unwrap().next().is_none());
        let app = Arc::new(App::new(data));
        assert!(!app.account.logged_in() && !app.sc.logged_in());
        let p = Arc::new(MpvPlayer::new(app, format!(r"\\.\pipe\flux-e04-{}", std::process::id())));
        let rt = crate::RT.get_or_init(|| tokio::runtime::Runtime::new().unwrap());
        let conn = rt.block_on(p.launch(Path::new("mpv/mpv.exe"), &[
            "--force-window=no".into(), "--vo=null".into(), "--ao=null".into()
        ])).unwrap();
        let _guard = rt.enter();
        p.attach(conn);
        silent_wav(&p);
        let wav = p.app.data_dir.join("silent.wav");
        let mut first = Song::new("local:a".into(), "A".into(), String::new(), 10, String::new());
        first.file = Some(wav.to_string_lossy().into_owned());
        p.app.library.upsert(first);
        let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let port = listener.local_addr().unwrap().port();
        let counts = Arc::new(Mutex::new((0, 0)));
        let resolver = counts.clone();
        let media = counts.clone();
        let routes = Router::new()
            .route("/resolve/:id", get(move || async move {
                resolver.lock().unwrap().0 += 1;
                tokio::time::sleep(Duration::from_millis(200)).await;
                vec![0u8; 4096]
            }))
            .route("/silent.wav", get(move || async move {
                media.lock().unwrap().1 += 1;
                std::fs::read(wav).unwrap()
            }));
        let server = rt.spawn(async move { axum::serve(listener, routes).await.unwrap() });
        for run in 0..3 {
            *counts.lock().unwrap() = (0, 0);
            let ids: Vec<_> = (0..4).map(|n| {
                let id = format!("yt:fixture-{port}-{run}{n}");
                p.app.library.upsert(Song::new(id.clone(), "test".into(), String::new(), 10, String::new()));
                id
            }).collect();
            let mut queue = vec!["local:a".to_owned()];
            queue.extend_from_slice(&ids[..3]);
            p.enqueue(queue, "replace", 0);
            let wait_ready = || {
                let start = Instant::now();
                while p.inner.lock().unwrap().state != 3 {
                    assert!(start.elapsed() < Duration::from_secs(5));
                    std::thread::sleep(Duration::from_millis(1));
                }
            };
            wait_ready();
            std::thread::sleep(Duration::from_millis(500));
            p.clear_upcoming();
            p.enqueue(vec![ids[3].clone()], "end", 0);
            std::thread::sleep(Duration::from_millis(500));
            let start = Instant::now();
            p.next();
            wait_ready();
            let ms = start.elapsed().as_millis();
            assert_eq!(p.current_id().as_ref(), Some(&ids[3]));
            let (requests, streams) = *counts.lock().unwrap();
            assert_eq!((requests, streams), (2, 1));
            println!("E04 next→file-loaded {ms} ms, resolver={requests}, wav={streams}, body={} B",
                requests * 4096 + streams * 160044);
        }
        // Hold a real HTTP response open and verify removing the successor
        // closes the connection before the provider has returned a URL.
        rt.block_on(async {
            use tokio::io::AsyncReadExt;
            let stalled = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let id = format!("yt:fixture-{}-slow", stalled.local_addr().unwrap().port());
            p.app.library.upsert(Song::new(id.clone(), "slow".into(), String::new(), 10, String::new()));
            tokio::time::timeout(Duration::from_secs(3), async {
                p.enqueue(vec![id], "end", 0);
                let (mut socket, _) = stalled.accept().await.unwrap();
                let mut byte = [0u8; 1];
                assert_eq!(socket.read(&mut byte).await.unwrap(), 1);
                p.clear_upcoming();
                let mut rest = Vec::new();
                if let Err(e) = socket.read_to_end(&mut rest).await {
                    assert_eq!(e.kind(), std::io::ErrorKind::ConnectionReset);
                }
                assert!(p.inner.lock().unwrap().preparation.is_none());
            }).await.expect("obsolete resolver connection remained open");
        });
        server.abort();
        p.stop();
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires bundled mpv, null output and isolated profile"]
    fn real_mpv_restart() {
        use std::time::Duration;
        fn until(check: impl Fn() -> bool) {
            for _ in 0..200 {
                if check() { return; }
                std::thread::sleep(Duration::from_millis(25));
            }
            panic!("mpv did not reach expected state");
        }

        let data = Path::new(&std::env::var("FLUX_TEST_DATA").unwrap()).to_owned();
        assert!(data.read_dir().unwrap().next().is_none());
        assert!(std::env::var("FLUX_MPV_ARGS").unwrap().contains("--ao=null"));
        let app = Arc::new(App::new(data));
        assert!(!app.account.logged_in() && !app.sc.logged_in());
        let p = Arc::new(MpvPlayer::new(app, format!(r"\\.\pipe\flux-e03-{}", std::process::id())));
        let rt = crate::RT.get_or_init(|| tokio::runtime::Runtime::new().unwrap());
        rt.block_on(p.start()).unwrap();
        silent_wav(&p);
        *p.test_stream.lock().unwrap() = Some(p.app.data_dir.join("silent.wav").to_string_lossy().into_owned());
        let queue = vec!["local:first".to_owned(), "local:second".to_owned()];
        {
            let mut g = p.inner.lock().unwrap();
            g.items = queue.clone();
            g.want = true;
        }
        p.load(0, 2500);
        until(|| p.is_playing() && p.position_ms() > 2600);
        let kill = || {
            let mut slot = p.proc.lock().unwrap();
            let child = slot.as_mut().unwrap();
            child.kill().unwrap();
            child.id()
        };
        let pid = || p.mpv_pid.load(Ordering::SeqCst);
        let pos = p.position_ms();
        let first = kill();
        until(|| pid() != 0 && pid() != first && p.is_playing() && p.position_ms() > pos);
        assert!(p.position_ms() < pos + 1500);
        assert_eq!(p.inner.lock().unwrap().items, queue);
        p.pause();
        until(|| p.paused.load(Ordering::SeqCst));
        let second = kill();
        until(|| pid() != 0 && pid() != second && p.inner.lock().unwrap().state == 1);
        std::thread::sleep(Duration::from_millis(300));
        assert!(!p.is_playing());
        assert!(!p.inner.lock().unwrap().want);
        p.play();
        until(|| p.is_playing());
        let third = kill();
        p.jump(1);
        until(|| pid() != 0 && pid() != third && p.is_playing() && p.position_ms() > 100);
        assert_eq!(p.current_id().as_ref(), Some(&queue[1]));
        assert!(p.position_ms() < 2000);
        assert_eq!(p.proc.lock().unwrap().as_ref().unwrap().id(), pid());
        p.stop();
        assert_eq!(pid(), 0);
        assert!(p.proc.lock().unwrap().is_none() && !p.pid_file.exists());
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires bundled mpv and isolated profile"]
    fn real_mpv_http_recovery() {
        use std::io::{Read, Write};
        use std::sync::atomic::AtomicUsize;
        use std::time::Duration;
        let data = Path::new(&std::env::var("FLUX_TEST_DATA").unwrap()).to_owned();
        assert!(data.read_dir().unwrap().next().is_none());
        let app = Arc::new(App::new(data));
        assert!(!app.account.logged_in() && !app.sc.logged_in());
        let pid = std::process::id();
        let player = Arc::new(MpvPlayer::new(app, format!(r"\\.\pipe\flux-e02-{pid}")));
        let rt = crate::RT.get_or_init(|| tokio::runtime::Runtime::new().unwrap());
        let conn = rt.block_on(player.launch(Path::new("mpv/mpv.exe"), &[
            "--force-window=no".into(), "--vo=null".into(), "--ao=null".into()
        ])).unwrap();
        let _guard = rt.enter();
        player.attach(conn);
        player.send_cmd(json!(["request_log_messages", "warn"]));
        player.send_cmd(json!(["observe_property", 2, "time-pos"]));
        let id = "yt:e02".to_owned();
        player.app.library.upsert(Song::new(id.clone(), "test".into(), String::new(), 10, String::new()));
        for (code, expected, success) in [(401, 1, false), (403, 2, false), (410, 2, false), (416, 2, false), (403, 1, true)] {
            let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = server.local_addr().unwrap();
            let count = Arc::new(AtomicUsize::new(0));
            let hits = count.clone();
            let p = player.clone();
            *player.test_stream.lock().unwrap() = Some(format!("http://{addr}/old"));
            std::thread::spawn(move || {
                for socket in server.incoming().take(expected) {
                    let Ok(mut socket) = socket else { break };
                    let mut buf = [0; 2048];
                    let _ = socket.read(&mut buf);
                    hits.fetch_add(1, Ordering::SeqCst);
                    if success {
                        *p.test_stream.lock().unwrap() = Some(p.app.data_dir.join("silent.wav").to_string_lossy().into_owned());
                    }
                    let _ = write!(socket, "HTTP/1.1 {code} Rejected\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                }
            });
            if success {
                silent_wav(&player);
            }
            let queue = vec![id.clone(), "local:next".into()];
            let token = {
                let mut g = player.inner.lock().unwrap();
                g.items = queue.clone();
                g.index = 0;
                g.want = true;
                g.state = 2;
                g.issue = None;
                g.retried = false;
                g.pending_seek_ms = 2500;
                g.advance_load();
                g.load_token
            };
            player.pos_ms.store(2500, Ordering::SeqCst);
            player.start_stream(id.clone(), token);
            for _ in 0..160 {
                std::thread::sleep(Duration::from_millis(50));
                let state = player.inner.lock().unwrap().state;
                if state == 5 || (success && state == 3 && player.position_ms() > 2600) { break; }
            }
            player.stream_failed(token, Some(StreamIssue::Auth), false);
            let g = player.inner.lock().unwrap();
            assert_eq!(g.items, queue);
            assert_eq!(g.index, 0);
            assert_eq!(g.state, if success { 3 } else { 5 }, "HTTP {code}");
            assert_eq!(count.load(Ordering::SeqCst), expected, "HTTP {code}");
            if success {
                assert!((2600..4000).contains(&player.position_ms()));
            } else {
                if code == 416 {
                    assert!(matches!(g.issue, Some(StreamIssue::Range | StreamIssue::Unavailable)));
                } else {
                    assert_eq!(g.issue, StreamIssue::http(code));
                }
                assert_eq!(player.position_ms(), 2500);
            }
        }
        // A local endpoint disconnects without a response. Keep the OS
        // network untouched and drive only the connectivity probe result.
        player.test_connected.store(false, Ordering::SeqCst);
        let endpoint = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        *player.test_stream.lock().unwrap() = Some(format!("http://{}/", endpoint.local_addr().unwrap()));
        std::thread::spawn(move || {
            if let Ok((mut socket, _)) = endpoint.accept() {
                let _ = socket.read(&mut [0; 2048]);
            }
        });
        player.load(0, 3200);
        for _ in 0..200 {
            if player.inner.lock().unwrap().issue == Some(StreamIssue::Offline) { break; }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(player.inner.lock().unwrap().issue, Some(StreamIssue::Offline));
        assert_eq!(player.position_ms(), 3200);
        *player.test_stream.lock().unwrap() = Some(player.app.data_dir.join("silent.wav").to_string_lossy().into_owned());
        player.test_connected.store(true, Ordering::SeqCst);
        for _ in 0..120 {
            if player.position_ms() > 3300 { break; }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!((3300..4500).contains(&player.position_ms()));
        assert_eq!(player.current_id(), Some(id));
        assert_eq!(player.inner.lock().unwrap().items[1], "local:next");
        player.stop();
    }
}
