// Kullanıcı ayarları (Kotlin Prefs). Anahtarlar arayüzdeki data-key'lerle aynı.
use crate::store::FileStore;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

pub struct Prefs {
    #[cfg(not(target_os = "android"))]
    pub discord: tokio::sync::watch::Sender<String>,
    store: FileStore,
    defaults: BTreeMap<&'static str, &'static str>,
}

impl Prefs {
    pub fn new(store: FileStore) -> Self {
        let mut defaults = BTreeMap::new();
        #[cfg(not(target_os = "android"))]
        defaults.insert("browserAutoLogin", "false");
        #[cfg(windows)]
        defaults.insert("closeToTray", "false");
        defaults.insert("quality", "high");
        defaults.insert("videoQuality", "720");
        #[cfg(target_os = "android")]
        defaults.insert("playMusicVideos", "false");
        defaults.insert("theme", "midnight");
        defaults.insert("style", "glass");
        defaults.insert("autoDl", "off");
        defaults.insert("tap", "now");
        defaults.insert("skipOffline", "true");
        defaults.insert("dlWifiOnly", "false");
        defaults.insert("radio", "true");
        // Eski sürümden gelen "radio":"false" değerini bir kez aç (varsayılan açık).
        defaults.insert("autoPlayV", "");
        defaults.insert("dlDir", "");
        defaults.insert("localDir", "");
        defaults.insert("volume", "100");
        defaults.insert("mode", "yt");
        defaults.insert("startMode", "last");
        defaults.insert("songLyricSources", "{}");
        defaults.insert("lyricsEnabled", "true");
        defaults.insert("lyricsAutoOpen", "false");
        defaults.insert("lyricsHighlight", "progress");
        defaults.insert(
            "lyricsProviders",
            "[{\"id\":\"better\",\"enabled\":true},{\"id\":\"unison\",\"enabled\":true},{\"id\":\"lrclib\",\"enabled\":true},{\"id\":\"youtube\",\"enabled\":true}]",
        );
        defaults.insert("smartShuffle", "true");
        defaults.insert("normalize", "off");
        defaults.insert("crossfadeSecs", "0");
        defaults.insert("hiddenRecommendations", "{}");
        defaults.insert("gapless", "true");
        #[cfg(not(target_os = "android"))]
        defaults.insert("discordSharing", "off");
        Prefs {
            #[cfg(not(target_os = "android"))]
            discord: tokio::sync::watch::Sender::new(
                store.get("discordSharing").unwrap_or_else(|| "off".into()),
            ),
            store,
            defaults,
        }
    }

    pub fn get(&self, key: &str) -> String {
        self.store
            .get(key)
            .or_else(|| self.defaults.get(key).map(|s| s.to_string()))
            .unwrap_or_default()
    }

    pub fn set(&self, key: &str, value: &str) {
        if self.defaults.contains_key(key) {
            self.store.put(key, Some(value));
            #[cfg(not(target_os = "android"))]
            if key == "discordSharing" {
                self.discord.send_replace(value.to_owned());
            }
        }
    }

    pub fn high(&self) -> bool {
        self.get("quality") != "low"
    }
    pub fn video_height(&self) -> u32 {
        match self.get("videoQuality").as_str() {
            "360" => 360,
            "480" => 480,
            "1080" => 1080,
            "best" => 4320,
            _ => 720,
        }
    }

    pub fn skip_offline(&self) -> bool {
        self.get("skipOffline") == "true"
    }

    pub fn json(&self) -> Value {
        let mut m = Map::new();
        for k in self.defaults.keys() {
            m.insert(k.to_string(), Value::String(self.get(k)));
        }
        #[cfg(not(target_os = "android"))]
        m.insert("customData".into(), Value::Bool(crate::arg("--data").is_some()));
        Value::Object(m)
    }
}
