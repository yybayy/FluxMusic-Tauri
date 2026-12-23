// Öneri motoru (Kotlin Suggestions.kt). Ekrandaki ÖNERİLEN ile sıraya girenler aynı:
// sıranın ilk YouTube şarkısına göre radyo panelinden öneriler toplar.
//
// Kotlin'de her şey oynatıcı iş parçacığında çalışıyordu; burada durum kilitlerle korunur.
// Ağ işi (radioPanel) tokio görevine atılır, sonuç dönünce kilitler altında uygulanır.
use crate::library::Song;
use crate::mpv::MpvPlayer;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, Weak};

// Match provider-qualified track IDs and complete artist credits. Labels are
// only used by the settings UI. Never write these exclusions to the library.
struct Hidden(Value);

impl Hidden {
    fn parse(raw: &str) -> Self {
        Self(serde_json::from_str(raw).unwrap_or(Value::Null))
    }

    fn allows(&self, song: &Song) -> bool {
        let artist = song.artist.trim().to_lowercase().replace("i\u{307}", "i").replace('ı', "i");
        self.0["songs"].get(&song.id).is_none() && self.0["artists"].get(artist).is_none()
    }
}

pub struct Suggestions {
    player: Mutex<Weak<MpvPlayer>>,
    json: Mutex<String>,
    chips_json: Mutex<String>,
    rev: AtomicI64,
    inner: Mutex<Inner>,
    busy: AtomicBool,
    want_skip: AtomicBool,
}

struct Inner {
    pending: Vec<Song>,
    anchor: Option<String>,
    last_ids: Vec<String>,
    from_suggest: HashSet<String>,
    shown: HashSet<String>,
    chips: Vec<Value>,
    chip_sel: i32,
}

impl Suggestions {
    pub fn new() -> Self {
        Suggestions {
            player: Mutex::new(Weak::new()),
            json: Mutex::new("[]".into()),
            chips_json: Mutex::new("{\"chips\":[],\"sel\":-1}".into()),
            rev: AtomicI64::new(0),
            inner: Mutex::new(Inner {
                pending: Vec::new(),
                anchor: None,
                last_ids: Vec::new(),
                from_suggest: HashSet::new(),
                shown: HashSet::new(),
                chips: Vec::new(),
                chip_sel: -1,
            }),
            busy: AtomicBool::new(false),
            want_skip: AtomicBool::new(false),
        }
    }

    /// Oynatıcı kurulduktan sonra kendini geri bağlar (döngüsel referans için Weak).
    pub fn set_player(&self, p: Weak<MpvPlayer>) {
        *self.player.lock().unwrap() = p;
    }

    pub fn json(&self) -> String {
        self.json.lock().unwrap().clone()
    }

    pub fn chips_json(&self) -> String {
        self.chips_json.lock().unwrap().clone()
    }

    pub fn rev(&self) -> i64 {
        self.rev.load(Ordering::SeqCst)
    }

    fn host(&self) -> Option<Arc<MpvPlayer>> {
        self.player.lock().unwrap().upgrade()
    }

    fn radio_on(&self, player: &MpvPlayer) -> bool {
        self.on(player) && player.repeat_off()
    }

    fn on(&self, player: &MpvPlayer) -> bool {
        player.app().prefs.get("radio") == "true"
    }

    pub fn filter_pending(&self, raw: &str) {
        let hidden = Hidden::parse(raw);
        self.inner.lock().unwrap().pending.retain(|s| hidden.allows(s));
        self.publish();
    }

    fn publish(&self) {
        let inner = self.inner.lock().unwrap();
        let arr: Vec<Value> = inner
            .pending
            .iter()
            .map(|s| {
                let mut o = s.ui_json();
                if let Some(m) = o.as_object_mut() {
                    m.insert("kind".into(), json!("song"));
                }
                o
            })
            .collect();
        *self.json.lock().unwrap() = Value::Array(arr).to_string();
        *self.chips_json.lock().unwrap() =
            json!({"chips": inner.chips, "sel": inner.chip_sel}).to_string();
        drop(inner);
        self.rev.fetch_add(1, Ordering::SeqCst);
    }

    /// Sıra değişti, şarkı geçti, sıra bitti ya da tekrar değişti.
    pub fn on_queue_changed(self: &Arc<Self>) {
        let player = match self.host() {
            Some(p) => p,
            None => return,
        };
        if !self.on(&player) {
            return;
        }
        let ids = player.ids();
        let prev: HashSet<String> = {
            let mut inner = self.inner.lock().unwrap();
            let prev = inner.last_ids.iter().cloned().collect();
            inner.last_ids = ids.clone();
            prev
        };
        let first = ids.iter().find(|i| i.starts_with("yt:")).cloned();
        let anchor = self.inner.lock().unwrap().anchor.clone();
        if first != anchor {
            {
                let mut inner = self.inner.lock().unwrap();
                inner.anchor = first.clone();
                inner.pending.clear();
                inner.shown.clear();
                inner.from_suggest.clear();
                inner.chips = Vec::new();
                inner.chip_sel = -1;
            }
            self.publish();
            if let Some(f) = first {
                self.fetch(player, vec![f], true);
            }
            return;
        }
        let pending_ids: HashSet<String> = self
            .inner
            .lock()
            .unwrap()
            .pending
            .iter()
            .map(|s| s.id.clone())
            .collect();
        let added: Vec<String> = ids.iter().filter(|i| !prev.contains(*i)).cloned().collect();
        {
            let mut inner = self.inner.lock().unwrap();
            for id in &added {
                if pending_ids.contains(id) {
                    inner.from_suggest.insert(id.clone());
                }
            }
        }
        let from_suggest = self.inner.lock().unwrap().from_suggest.clone();
        let user_added: Vec<String> = added
            .iter()
            .filter(|i| {
                i.starts_with("yt:") && !pending_ids.contains(*i) && !from_suggest.contains(*i)
            })
            .cloned()
            .collect();
        let have: HashSet<String> = ids.iter().cloned().collect();
        let removed_any = {
            let mut inner = self.inner.lock().unwrap();
            let n = inner.pending.len();
            inner.pending.retain(|s| !have.contains(&s.id));
            n != inner.pending.len()
        };
        if removed_any {
            self.publish();
        }
        if !user_added.is_empty() && !prev.is_empty() {
            let cur = player.current_id().filter(|c| c.starts_with("yt:"));
            let mut seeds: Vec<String> = user_added.iter().rev().take(2).rev().cloned().collect();
            if let Some(c) = cur {
                seeds.push(c);
            }
            let mut seen = HashSet::new();
            seeds.retain(|s| seen.insert(s.clone()));
            self.fetch(player, seeds, true);
            return;
        }
        if !self.radio_on(&player) || ids.is_empty() || player.has_next() {
            return;
        }
        if player.ended() {
            let pend_empty = self.inner.lock().unwrap().pending.is_empty();
            if !pend_empty {
                self.append_one(&player, true);
            } else {
                let s = self.seeds(&player);
                self.fetch(player, s, false);
            }
        }
    }

    /// Çalarken saniyede bir: son şarkının bitmesine 8 sn kala sıradaki öneriyi koy.
    pub fn near_end(self: &Arc<Self>, playing: bool, dur_ms: i64, pos_ms: i64) {
        let player = match self.host() {
            Some(p) => p,
            None => return,
        };
        if !playing || !self.radio_on(&player) || player.has_next() || dur_ms <= 0 {
            return;
        }
        if dur_ms - pos_ms > 8000 {
            return;
        }
        if !self.inner.lock().unwrap().pending.is_empty() {
            self.append_one(&player, false);
        } else {
            let s = self.seeds(&player);
            self.fetch(player, s, false);
        }
    }

    fn seeds(&self, player: &MpvPlayer) -> Vec<String> {
        let ids = player.ids();
        let yt: Vec<String> = ids
            .iter()
            .filter(|i| i.starts_with("yt:"))
            .cloned()
            .collect();
        let cur = player.current_id().filter(|c| c.starts_with("yt:"));
        let mut all: Vec<String> = Vec::new();
        if let Some(c) = cur {
            all.push(c);
        }
        let mut shuffled = yt;
        {
            use rand::seq::SliceRandom;
            shuffled.shuffle(&mut rand::thread_rng());
        }
        all.extend(shuffled);
        let mut seen = HashSet::new();
        all.retain(|s| seen.insert(s.clone()));
        all.truncate(3);
        all
    }

    pub fn can_skip(&self) -> bool {
        let player = match self.host() {
            Some(p) => p,
            None => return false,
        };
        self.radio_on(&player) && !player.has_next() && !player.ids().is_empty()
    }

    /// Son şarkıdayken ⏭: önerilerden sıradakini çal.
    pub fn skip(self: &Arc<Self>) {
        let player = match self.host() {
            Some(p) => p,
            None => return,
        };
        if !self.inner.lock().unwrap().pending.is_empty() {
            self.append_one(&player, true);
            return;
        }
        self.want_skip.store(true, Ordering::SeqCst);
        let s = self.seeds(&player);
        self.fetch(player, s, false);
    }

    /// ↻: farklı tohumlarla yeni öneriler (gösterilmişleri atlayarak).
    pub fn refresh(self: &Arc<Self>) {
        let player = match self.host() {
            Some(p) => p,
            None => return,
        };
        {
            let mut inner = self.inner.lock().unwrap();
            if inner.anchor.is_none() {
                inner.anchor = player.ids().into_iter().find(|i| i.starts_with("yt:"));
            }
            let ids: Vec<String> = inner.pending.iter().map(|s| s.id.clone()).collect();
            for id in ids {
                inner.shown.insert(id);
            }
            inner.pending.clear();
        }
        self.publish();
        let s = self.seeds(&player);
        self.fetch(player, s, true);
    }

    /// Tür / dil düğmesi (-1: hepsi).
    pub fn set_chip(self: &Arc<Self>, i: i32) {
        let player = match self.host() {
            Some(p) => p,
            None => return,
        };
        {
            let mut inner = self.inner.lock().unwrap();
            let n = inner.chips.len() as i32;
            inner.chip_sel = if i >= 0 && i < n { i } else { -1 };
            inner.pending.clear();
        }
        self.publish();
        let s = self.seeds(&player);
        self.fetch(player, s, true);
    }

    fn fetch(self: &Arc<Self>, player: Arc<MpvPlayer>, seed_ids: Vec<String>, replace: bool) {
        if self.busy.swap(true, Ordering::SeqCst) {
            return;
        }
        if !crate::net::online() || seed_ids.is_empty() {
            self.busy.store(false, Ordering::SeqCst);
            return;
        }
        let app = player.app().clone();
        let me = self.clone();
        let (exclude, for_anchor, chip) = {
            let mut ex: HashSet<String> = player.ids().into_iter().collect();
            let inner = me.inner.lock().unwrap();
            for s in &inner.pending {
                ex.insert(s.id.clone());
            }
            ex.extend(inner.shown.iter().cloned());
            let chip = if inner.chip_sel >= 0 {
                inner.chips.get(inner.chip_sel as usize).cloned()
            } else {
                None
            };
            (ex, inner.anchor.clone(), chip)
        };
        tokio::spawn(async move {
            let mut new_chips: Option<Vec<Value>> = None;
            let mut same: Vec<Song> = Vec::new();
            let mut similar: Vec<Song> = Vec::new();
            let mut discover: Vec<Song> = Vec::new();
            let seed_set: HashSet<String> = seed_ids.iter().cloned().collect();
            let anchor_artist = seed_ids
                .iter()
                .find_map(|id| app.library.get(id))
                .map(|s| s.artist)
                .unwrap_or_default();

            // ~%40 benzer/tür: kaynak servisin radyo paneli.
            match &chip {
                Some(c) => {
                    let sid = seed_ids[0].trim_start_matches("yt:").to_string();
                    if let Ok(r) = crate::ytmusic::radio_panel(&app, &sid, Some(c)).await {
                        similar.extend(parse_songs(r.get("songs")));
                    }
                }
                None => {
                    for (i, sid) in seed_ids.iter().enumerate() {
                        let s = sid.trim_start_matches("yt:").to_string();
                        if let Ok(r) = crate::ytmusic::radio_panel(&app, &s, None).await {
                            if i == 0 {
                                new_chips = r.get("chips").and_then(|x| x.as_array()).cloned();
                            }
                            similar.extend(parse_songs(r.get("songs")));
                        }
                    }
                }
            }

            // ~%40 aynı sanatçı: sanatçı adıyla ara, eşleşenleri al.
            if !anchor_artist.is_empty() {
                if let Ok(v) = crate::ytmusic::search(&app, &anchor_artist, "songs").await {
                    for sg in parse_songs(Some(&v)) {
                        if artist_matches(&sg.artist, &anchor_artist) && !seed_set.contains(&sg.id) {
                            same.push(sg);
                        }
                    }
                }
            }

            // ~%20 keşif: zevk profilinde sevilen bir sanatçıdan.
            if let Some(name) = app
                .taste
                .top_artists(6)
                .into_iter()
                .find(|a| !a.is_empty() && !artist_matches(&anchor_artist, a))
            {
                if let Ok(v) = crate::ytmusic::search(&app, &name, "songs").await {
                    for sg in parse_songs(Some(&v)) {
                        if !artist_matches(&sg.artist, &anchor_artist) {
                            discover.push(sg);
                        }
                    }
                }
            }
            // Keşif boşsa: radyodaki farklı sanatçılardan doldur.
            if discover.is_empty() {
                discover.extend(
                    similar
                        .iter()
                        .filter(|s| !artist_matches(&s.artist, &anchor_artist))
                        .cloned(),
                );
            }

            let hidden = Hidden::parse(&app.prefs.get("hiddenRecommendations"));
            for pool in [&mut same, &mut similar, &mut discover] {
                pool.retain(|s| hidden.allows(s));
            }
            let mut queue: Vec<String> = player.ids();
            queue.extend(exclude.iter().cloned());
            let recent = app.taste.recent(crate::taste::HISTORY);
            let picked = crate::taste::mix(same, similar, discover, 10, &recent, &queue, &app.taste);
            me.apply(&player, for_anchor, new_chips, picked, replace);
            me.busy.store(false, Ordering::SeqCst);
        });
    }

    fn apply(
        self: &Arc<Self>,
        player: &Arc<MpvPlayer>,
        for_anchor: Option<String>,
        new_chips: Option<Vec<Value>>,
        merged: Vec<Song>,
        replace: bool,
    ) {
        {
            let mut inner = self.inner.lock().unwrap();
            if inner.anchor != for_anchor {
                return;
            }
            if let Some(c) = new_chips {
                if !c.is_empty() && inner.chip_sel < 0 {
                    inner.chips = c;
                }
            }
            if replace {
                inner.pending.clear();
            }
            let ids = player.ids();
            let have: HashSet<String> = ids.iter().cloned().collect();
            let lib = player.library();
            let mut keys: HashSet<String> = HashSet::new();
            for id in &ids {
                if let Some(s) = lib.get(id) {
                    keys.insert(song_key(&s.title, &s.artist));
                }
            }
            for s in &inner.pending {
                keys.insert(song_key(&s.title, &s.artist));
            }
            // The preference can change while the radio request is in flight.
            let hidden = Hidden::parse(&player.app().prefs.get("hiddenRecommendations"));
            for sg in merged.into_iter().filter(|s| hidden.allows(s)) {
                if inner.pending.len() >= 10 {
                    break;
                }
                if have.contains(&sg.id) || inner.pending.iter().any(|p| p.id == sg.id) {
                    continue;
                }
                if !keys.insert(song_key(&sg.title, &sg.artist)) {
                    continue;
                }
                inner.pending.push(sg);
            }
        }
        self.publish();
        let want_skip = self.want_skip.swap(false, Ordering::SeqCst);
        if want_skip {
            if !self.inner.lock().unwrap().pending.is_empty() {
                self.append_one(player, true);
            }
        } else if player.ended() && self.radio_on(player) && !player.has_next() {
            self.append_one(player, true);
        }
    }

    fn append_one(&self, player: &Arc<MpvPlayer>, start_now: bool) {
        let have: HashSet<String> = player.ids().into_iter().collect();
        let next = {
            let mut inner = self.inner.lock().unwrap();
            let hidden = Hidden::parse(&player.app().prefs.get("hiddenRecommendations"));
            inner.pending.retain(|s| !have.contains(&s.id) && hidden.allows(s));
            if inner.pending.is_empty() {
                None
            } else {
                Some(inner.pending.remove(0))
            }
        };
        let next = match next {
            Some(n) => n,
            None => {
                self.publish();
                return;
            }
        };
        {
            let mut inner = self.inner.lock().unwrap();
            inner.from_suggest.insert(next.id.clone());
            inner.shown.insert(next.id.clone());
        }
        self.publish();
        player.mark_auto(&next.id);
        let song = player.library().upsert(next);
        player.append(song, start_now);
    }
}

impl Default for Suggestions {
    fn default() -> Self {
        Self::new()
    }
}

/// JSON dizisini şarkılara çevir (radyo/arama yanıtları).
fn parse_songs(v: Option<&Value>) -> Vec<Song> {
    v.and_then(|x| x.as_array())
        .map(|a| a.iter().filter_map(Song::from_json).collect())
        .unwrap_or_default()
}

/// İki sanatçı adı aynı sanatçıyı mı gösteriyor (küçük harf, içerme).
fn artist_matches(a: &str, b: &str) -> bool {
    let a = a.trim().to_lowercase();
    let b = b.trim().to_lowercase();
    !a.is_empty() && !b.is_empty() && (a.contains(&b) || b.contains(&a))
}

/// Aynı şarkının farklı yüklemeleri (aynı ad + sanatçı) bir kez görünsün.
pub fn song_key(title: &str, artist: &str) -> String {
    // Desenler sabittir; eskiden her çağrıda yeniden derleniyordu (sıra her
    // değiştiğinde N kez). Bir kez derlenip paylaşılır; davranış birebir aynı.
    fn paren() -> &'static regex_lite::Regex {
        static R: std::sync::OnceLock<regex_lite::Regex> = std::sync::OnceLock::new();
        R.get_or_init(|| regex_lite::Regex::new(r"\(.*?\)|\[.*?\]").unwrap())
    }
    fn kw() -> &'static regex_lite::Regex {
        static R: std::sync::OnceLock<regex_lite::Regex> = std::sync::OnceLock::new();
        R.get_or_init(|| {
            regex_lite::Regex::new(
                r"(?i)\b(official|video|audio|lyrics?|music|hd|4k|klip|sözleri)\b",
            )
            .unwrap()
        })
    }
    fn norm(x: &str) -> String {
        let lowered = x.to_lowercase();
        let step = paren().replace_all(&lowered, " ");
        let step = kw().replace_all(&step, " ");
        let mut out = String::with_capacity(step.len());
        let mut last_space = false;
        for c in step.chars() {
            if c.is_alphanumeric() {
                out.push(c);
                last_space = false;
            } else if !last_space {
                out.push(' ');
                last_space = true;
            }
        }
        out.trim().to_string()
    }
    let a = artist
        .split(|c: char| c == ',')
        .next()
        .unwrap_or("")
        .to_string();
    // " & ", " ve ", " feat", " ft." ayraçlarından ilkine kadar.
    let mut cut = a.len();
    for sep in [" & ", " ve ", " feat", " ft.", "&"] {
        if let Some(i) = a.find(sep) {
            if i < cut {
                cut = i;
            }
        }
    }
    let a = &a[..cut];
    format!("{}|{}", norm(title), norm(a))
}

#[test]
fn hidden_recommendations_prune_pending_without_changing_the_source() {
    let engine = Suggestions::new();
    let song = |id: &str, artist: &str| Song::new(id.into(), id.into(), artist.into(), 60, String::new());
    let source = vec![song("yt:1", "A"), song("sc:1", "A"), song("yt:2", "  ŞARKICI İKİ ")];
    engine.inner.lock().unwrap().pending = source.clone();
    engine.filter_pending(r#"{"songs":{"yt:1":"Title"},"artists":{"şarkici iki":"Şarkıcı İki"}}"#);
    assert_eq!(engine.rev(), 1);
    assert_eq!(engine.inner.lock().unwrap().pending.len(), 1);
    assert_eq!(engine.inner.lock().unwrap().pending[0].id, "sc:1");
    let restored = Hidden::parse("{}");
    assert_eq!(source.iter().filter(|s| restored.allows(s)).count(), 3);
}
