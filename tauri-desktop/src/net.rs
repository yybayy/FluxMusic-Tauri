// Ortak HTTP istemcisi ve "internet var mı?" soruları (Kotlin Net).
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

pub const UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:140.0) Gecko/20100101 Firefox/140.0";

static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();

pub fn client() -> &'static reqwest::Client {
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(10))
            .timeout(std::time::Duration::from_secs(30))
            .user_agent(UA)
            .pool_max_idle_per_host(8)
            .tcp_keepalive(std::time::Duration::from_secs(60))
            .build()
            .expect("http client")
    })
}

/// YouTube akış adresleri bu başlıklarla daha az 403 veriyor.
pub fn stream_headers() -> [(&'static str, &'static str); 2] {
    [
        ("Origin", "https://www.youtube.com"),
        ("Referer", "https://www.youtube.com/"),
    ]
}

// Çevrimiçi durumu arka planda dakikada bir güncellenir; köprü yoklaması bunu
// sadece okur (ağ isteği arayüz iş parçacığını bekletmesin).
static ONLINE: AtomicBool = AtomicBool::new(true);
static UI_VISIBLE: AtomicBool = AtomicBool::new(true);

pub fn online() -> bool {
    ONLINE.load(Ordering::Relaxed)
}

fn set_online(v: bool) {
    ONLINE.store(v, Ordering::Relaxed);
}

pub fn set_ui_visible(visible: bool) {
    UI_VISIBLE.store(visible, Ordering::Relaxed);
}

/// Tek seferlik çevrimiçi kontrolü. Pencere geri geldiğinde anında yenilenir.
pub async fn probe_once() {
    let ok = tokio::time::timeout(
        std::time::Duration::from_secs(4),
        client().head("https://www.youtube.com/generate_204").send(),
    )
    .await
    .map(|r| r.is_ok())
    .unwrap_or(false);
    set_online(ok);
}

/// Arka plan görevi: çevrimiçi durumunu yokla (main içinde başlatılır).
pub async fn probe_loop() {
    loop {
        if UI_VISIBLE.load(Ordering::Relaxed) {
            probe_once().await;
        }
        // Daha seyrek kontrol; gizli pencerede hiç ağ yoklaması yapma.
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
    }
}

pub fn unmetered() -> bool {
    true
}
