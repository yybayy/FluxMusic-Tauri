// Uygulama durumu (Kotlin Platform/App). Tüm modüller bu tek nesne üzerinden çalışır.
use crate::downloads::Downloads;
use crate::library::Library;
use crate::logbook::Logbook;
use crate::prefs::Prefs;
use crate::sc::ScState;
use crate::secure_store::SecureStore;
use crate::store::FileStore;
use crate::ytmusic::Account;
use std::path::PathBuf;

pub struct App {
    pub data_dir: PathBuf,
    pub taste: crate::taste::Taste,
    pub library: Library,
    pub prefs: Prefs,
    pub log: Logbook,
    pub downloads: Downloads,
    pub account: Account,
    pub account_store: FileStore,
    pub yt_secure: Option<SecureStore>,
    /// Windows dışında (Android/Linux) YouTube çerezi burada tutulur.
    pub yt_cookie_store: FileStore,
    pub lastfm_secure: Option<SecureStore>,
    pub persist_yt_cookie: bool,
    pub sc: ScState,
    pub sc_store: FileStore,
    pub sc_yt_store: FileStore,
}

impl App {
    /// Veri klasörünü kur ve tüm alt kayıtları aç (Kotlin Main + Platform).
    pub fn new(data_dir: PathBuf) -> App {
        std::fs::create_dir_all(&data_dir).ok();
        let log = Logbook::new();
        let prefs = Prefs::new(FileStore::open(data_dir.join("prefs.json")));
        let library = Library::init(&data_dir, &prefs.get("dlDir"), &log);
        let yt_secure = if crate::desktop::windows() {
            Some(SecureStore::open(data_dir.join("youtube-protected.json")))
        } else {
            None
        };
        let lastfm_secure = if crate::desktop::windows() {
            Some(SecureStore::open(data_dir.join("lastfm-protected.json")))
        } else {
            None
        };
        let persist_yt_cookie = yt_secure.is_some();
        App {
            taste: crate::taste::Taste::open(data_dir.join("taste.json")),
            library,
            prefs,
            log,
            downloads: Downloads::new(),
            account: Account::new(),
            account_store: FileStore::open(data_dir.join("account.json")),
            yt_secure,
            yt_cookie_store: FileStore::open(data_dir.join("youtube-cookie.json")),
            lastfm_secure,
            persist_yt_cookie,
            sc: ScState::new(),
            sc_store: FileStore::open(data_dir.join("sc.json")),
            sc_yt_store: FileStore::open(data_dir.join("scyt.json")),
            data_dir,
        }
    }
}
