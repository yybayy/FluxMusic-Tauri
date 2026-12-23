// Yerel zevk profili (JSON) ve radyo karışımı seçimi.
//
// Sunucu/hesap gerekmez: yalnızca yerel dinleme davranışından öğrenir.
//   + puan: beğeni, sonuna kadar dinleme
//   - puan: ilk 20-30 sn içinde atlama
// Karışım: ~%40 aynı sanatçı, ~%40 benzer/tür, ~%20 kişisel keşif.
use crate::library::Song;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;

/// Kaç son şarkı tekrar önerilmesin.
pub const HISTORY: usize = 50;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bucket {
    SameArtist,
    Similar,
    Discover,
}

#[derive(Clone, Default)]
struct Entry {
    score: f64,
    plays: u32,
    skips: u32,
    liked: bool,
}

impl Entry {
    fn to_json(&self) -> Value {
        json!({
            "score": self.score,
            "plays": self.plays,
            "skips": self.skips,
            "liked": self.liked,
        })
    }

    fn from_json(v: &Value) -> Entry {
        Entry {
            score: v.get("score").and_then(|x| x.as_f64()).unwrap_or(0.0),
            plays: v.get("plays").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
            skips: v.get("skips").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
            liked: v.get("liked").and_then(|x| x.as_bool()).unwrap_or(false),
        }
    }
}

pub struct Taste {
    path: PathBuf,
    songs: Mutex<HashMap<String, Entry>>,
    artists: Mutex<HashMap<String, Entry>>,
    recent: Mutex<Vec<String>>,
}

impl Taste {
    pub fn open(path: PathBuf) -> Taste {
        let t = Taste {
            path,
            songs: Mutex::new(HashMap::new()),
            artists: Mutex::new(HashMap::new()),
            recent: Mutex::new(Vec::new()),
        };
        t.load();
        t
    }

    fn load(&self) {
        let txt = match std::fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(_) => return,
        };
        let o: Value = match serde_json::from_str(&txt) {
            Ok(v) => v,
            Err(_) => return,
        };
        if let Some(m) = o.get("songs").and_then(|x| x.as_object()) {
            let mut songs = self.songs.lock().unwrap();
            for (k, v) in m {
                songs.insert(k.clone(), Entry::from_json(v));
            }
        }
        if let Some(m) = o.get("artists").and_then(|x| x.as_object()) {
            let mut artists = self.artists.lock().unwrap();
            for (k, v) in m {
                artists.insert(k.clone(), Entry::from_json(v));
            }
        }
        if let Some(a) = o.get("recent").and_then(|x| x.as_array()) {
            let mut recent = self.recent.lock().unwrap();
            *recent = a
                .iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect();
            truncate_recent(&mut recent);
        }
    }

    fn save(&self) {
        let songs = self.songs.lock().unwrap();
        let artists = self.artists.lock().unwrap();
        let recent = self.recent.lock().unwrap();
        let mut sm = Map::new();
        for (k, v) in songs.iter() {
            sm.insert(k.clone(), v.to_json());
        }
        let mut am = Map::new();
        for (k, v) in artists.iter() {
            am.insert(k.clone(), v.to_json());
        }
        let o = json!({
            "songs": Value::Object(sm),
            "artists": Value::Object(am),
            "recent": Value::Array(recent.iter().map(|s| json!(s)).collect::<Vec<_>>()),
        });
        crate::util::write_atomic(&self.path, o.to_string().as_bytes());
    }

    fn artist_entry<'a>(m: &'a mut HashMap<String, Entry>, name: &str) -> &'a mut Entry {
        m.entry(norm_artist(name)).or_default()
    }

    /// Şarkı çalmaya başladı: son-50 listesine ekle.
    pub fn record_start(&self, song: &Song) {
        {
            let mut recent = self.recent.lock().unwrap();
            recent.retain(|x| x != &song.id);
            recent.push(song.id.clone());
            truncate_recent(&mut recent);
        }
        // Dinleme sıklığı sinyali: her başlatmada parça ve sanatçı sayacı artar.
        {
            let mut songs = self.songs.lock().unwrap();
            let e = songs.entry(song.id.clone()).or_default();
            e.plays += 1;
        }
        {
            let mut artists = self.artists.lock().unwrap();
            let e = Self::artist_entry(&mut artists, &song.artist);
            e.plays += 1;
        }
        self.save();
    }

    /// Sonuna kadar dinlendi: artı puan.
    pub fn record_finish(&self, id: &str, artist: &str) {
        {
            let mut songs = self.songs.lock().unwrap();
            let e = songs.entry(id.to_string()).or_default();
            e.score = (e.score + 1.5).clamp(-20.0, 20.0);
        }
        {
            let mut artists = self.artists.lock().unwrap();
            let e = Self::artist_entry(&mut artists, artist);
            e.score = (e.score + 1.0).clamp(-20.0, 20.0);
        }
        self.save();
    }

    /// İlk 30 sn içinde atlandı: eksi puan.
    pub fn record_skip(&self, id: &str, artist: &str) {
        {
            let mut songs = self.songs.lock().unwrap();
            let e = songs.entry(id.to_string()).or_default();
            e.skips += 1;
            e.score = (e.score - 2.0).clamp(-20.0, 20.0);
        }
        {
            let mut artists = self.artists.lock().unwrap();
            let e = Self::artist_entry(&mut artists, artist);
            e.skips += 1;
            e.score = (e.score - 1.5).clamp(-20.0, 20.0);
        }
        self.save();
    }

    pub fn record_like(&self, id: &str, artist: &str, liked: bool) {
        let delta = if liked { 3.0 } else { -3.0 };
        {
            let mut songs = self.songs.lock().unwrap();
            let e = songs.entry(id.to_string()).or_default();
            e.liked = liked;
            e.score = (e.score + delta).clamp(-20.0, 20.0);
        }
        {
            let mut artists = self.artists.lock().unwrap();
            let e = Self::artist_entry(&mut artists, artist);
            e.score = (e.score + delta / 2.0).clamp(-20.0, 20.0);
        }
        self.save();
    }

    pub fn song_score(&self, id: &str) -> f64 {
        self.songs
            .lock()
            .unwrap()
            .get(id)
            .map(|e| e.score)
            .unwrap_or(0.0)
    }

    pub fn artist_score(&self, artist: &str) -> f64 {
        self.artists
            .lock()
            .unwrap()
            .get(&norm_artist(artist))
            .map(|e| e.score)
            .unwrap_or(0.0)
    }

    pub fn is_liked(&self, id: &str) -> bool {
        self.songs
            .lock()
            .unwrap()
            .get(id)
            .map(|e| e.liked)
            .unwrap_or(false)
    }

    /// Son çalınan şarkılar (yeniden eskiye).
    pub fn recent(&self, n: usize) -> Vec<String> {
        let recent = self.recent.lock().unwrap();
        recent.iter().rev().take(n).cloned().collect()
    }

    /// Geçmişteki toplam atlanan/ses oranı (keşif ağırlığını ayarlamak için).
    pub fn skip_ratio(&self) -> f64 {
        let songs = self.songs.lock().unwrap();
        let (mut plays, mut skips) = (0u32, 0u32);
        for e in songs.values() {
            plays += e.plays;
            skips += e.skips;
        }
        if plays + skips == 0 {
            0.0
        } else {
            skips as f64 / (plays + skips) as f64
        }
    }

    /// Kaç şarkı geçmişi var (soğuk başlangıç tespiti).
    pub fn history_len(&self) -> usize {
        self.recent.lock().unwrap().len()
    }

    /// En baskın sanatçının payı (0..1). Yüksekse çeşitlendirme artırılır.
    pub fn top_artist_share(&self) -> f64 {
        let artists = self.artists.lock().unwrap();
        if artists.is_empty() {
            return 0.0;
        }
        let vals: Vec<f64> = artists
            .values()
            .map(|e| (e.score.max(0.0) + 1.0) + e.plays as f64 * 0.1)
            .collect();
        let total: f64 = vals.iter().sum();
        let max = vals.iter().cloned().fold(0.0f64, f64::max);
        if total <= 0.0 {
            0.0
        } else {
            max / total
        }
    }

    /// Keşif için en çok sevilen sanatçılar (en yüksek puanlı).
    pub fn top_artists(&self, n: usize) -> Vec<String> {
        let artists = self.artists.lock().unwrap();
        let mut v: Vec<(String, f64)> = artists
            .iter()
            .filter(|(_, e)| e.score > 0.0)
            .map(|(k, e)| (k.clone(), e.score))
            .collect();
        v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        v.into_iter().take(n).map(|(k, _)| k).collect()
    }
}

fn truncate_recent(v: &mut Vec<String>) {
    while v.len() > HISTORY {
        v.remove(0);
    }
}

fn norm_artist(a: &str) -> String {
    a.split(|c: char| c == ',' || c == '&' || c == '·')
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase()
}

/// Karışımı seç: havuzları birleştir, tekrar/atlananları ele, 40/40/20 böl.
pub fn mix(
    same: Vec<Song>,
    similar: Vec<Song>,
    discover: Vec<Song>,
    target: usize,
    recent: &[String],
    queue: &[String],
    taste: &Taste,
) -> Vec<Song> {
    let recent_set: HashSet<&String> = recent.iter().collect();
    let queue_set: HashSet<&String> = queue.iter().collect();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut seen_keys: HashSet<String> = HashSet::new();

    let mut clean = |list: Vec<Song>| -> Vec<Song> {
        let mut out = Vec::new();
        for s in list {
            if recent_set.contains(&s.id) || queue_set.contains(&s.id) {
                continue;
            }
            if !seen_ids.insert(s.id.clone()) {
                continue;
            }
            // Yoğun atlanan sanatçı/şarkı azalsın; beğenilen her zaman kalsın.
            if !s.liked && !taste.is_liked(&s.id) && taste.song_score(&s.id) <= -4.0 {
                continue;
            }
            if taste.artist_score(&s.artist) <= -4.0 && !taste.is_liked(&s.id) {
                continue;
            }
            let key = crate::suggestions::song_key(&s.title, &s.artist);
            if !seen_keys.insert(key) {
                continue;
            }
            out.push(s);
        }
        out
    };

    let mut same = clean(same);
    let mut similar = clean(similar);
    let mut discover = clean(discover);

    // Dinamik oranlar: sabit 40/40/20 yerine geçmiş, atlanma ve çeşitlilik sinyallerine göre.
    let history = taste.history_len();
    let skip_ratio = taste.skip_ratio();
    let concentration = taste.top_artist_share();
    let (mut w_same, mut w_sim, mut w_disc) = (0.4f64, 0.4f64, 0.2f64);
    if history < 10 {
        // Soğuk başlangıç: keşfi artır.
        w_disc += 0.2;
        w_same -= 0.1;
        w_sim -= 0.1;
    }
    if concentration > 0.4 {
        // Tek sanatçı baskın: çeşitlendirmeyi artır.
        w_disc += 0.15;
        w_same -= 0.15;
    }
    if skip_ratio > 0.3 {
        // Çok atlama: keşfi artır, aynı sanatçıyı azalt.
        w_disc += 0.1;
        w_same -= 0.05;
        w_sim -= 0.05;
    }
    w_same = w_same.clamp(0.1, 0.6);
    w_sim = w_sim.clamp(0.1, 0.6);
    w_disc = w_disc.clamp(0.1, 0.6);
    let sum = w_same + w_sim + w_disc;
    w_same /= sum;
    w_sim /= sum;
    let n_same = (target as f64 * w_same).round() as usize;
    let n_similar = (target as f64 * w_sim).round() as usize;
    let n_discover = target.saturating_sub(n_same + n_similar);

    let mut out: Vec<Song> = Vec::with_capacity(target);
    take(&mut out, &mut same, n_same, taste);
    take(&mut out, &mut similar, n_similar, taste);
    take(&mut out, &mut discover, n_discover, taste);
    // Kota dolmadıysa (ağ az sonuç döndü) kalan havuzlardan tamamla.
    if out.len() < target {
        take(&mut out, &mut discover, target, taste);
        take(&mut out, &mut similar, target, taste);
        take(&mut out, &mut same, target, taste);
    }
    out.truncate(target);
    out
}

/// Havuzdan en fazla n şarkı al (yüksek puanlılar önce, eşitlerde rastgele).
fn take(out: &mut Vec<Song>, pool: &mut Vec<Song>, n: usize, taste: &Taste) {
    use rand::seq::SliceRandom;
    pool.shuffle(&mut rand::thread_rng());
    pool.sort_by(|a, b| {
        taste
            .song_score(&b.id)
            .partial_cmp(&taste.song_score(&a.id))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut taken = 0usize;
    while taken < n && !pool.is_empty() {
        let s = pool.remove(0);
        if out.iter().any(|x| x.id == s.id) {
            continue;
        }
        out.push(s);
        taken += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn song(id: &str, artist: &str) -> Song {
        Song::new(
            format!("yt:{id}"),
            format!("şarkı {id}"),
            artist.to_string(),
            200,
            String::new(),
        )
    }

    fn taste() -> Taste {
        Taste::open(PathBuf::from(format!(
            "{}/flux-taste-test-{}-{:?}.json",
            std::env::temp_dir().display(),
            std::process::id(), std::thread::current().id()
        )))
    }

    #[test]
    fn mix_skips_recent_and_queue() {
        let t = taste();
        let same = vec![song("a", "A"), song("b", "A")];
        let similar = vec![song("c", "B"), song("d", "B")];
        let discover = vec![song("e", "C")];
        let out = mix(
            same,
            similar,
            discover,
            3,
            &["yt:a".to_string()],
            &["yt:c".to_string()],
            &t,
        );
        assert!(!out.iter().any(|s| s.id == "yt:a" || s.id == "yt:c"));
        assert_eq!(out.len(), 3);
    }

    #[test]
    fn mix_is_about_40_40_20() {
        let t = taste();
        let same: Vec<Song> = (0..10).map(|i| song(&format!("s{i}"), "A")).collect();
        let similar: Vec<Song> = (0..10).map(|i| song(&format!("m{i}"), "B")).collect();
        let discover: Vec<Song> = (0..10).map(|i| song(&format!("d{i}"), "C")).collect();
        let out = mix(same, similar, discover, 10, &[], &[], &t);
        assert_eq!(out.len(), 10);
        let a = out.iter().filter(|s| s.artist == "A").count();
        let b = out.iter().filter(|s| s.artist == "B").count();
        let c = out.iter().filter(|s| s.artist == "C").count();
        // Soğuk başlangıç (geçmiş yok): keşif ağırlığı daha yüksek.
        assert_eq!((a, b, c), (3, 3, 4));
    }

    #[test]
    fn heavily_skipped_artist_is_reduced() {
        let t = taste();
        for _ in 0..4 {
            t.record_skip("yt:x", "Kötü Sanatçı");
        }
        let same = vec![song("1", "Kötü Sanatçı")];
        let similar = vec![song("2", "İyi")];
        let out = mix(same, similar, vec![], 2, &[], &[], &t);
        assert!(!out.iter().any(|s| s.artist == "Kötü Sanatçı"));
    }

    #[test]
    fn liked_song_beats_skipped_in_artist_pool() {
        let t = taste();
        t.record_like("yt:sev", "A", true);
        t.record_skip("yt:kotu", "A");
        t.record_skip("yt:kotu", "A");
        let same = vec![song("kotu", "A"), song("sev", "A")];
        let out = mix(same, vec![], vec![], 1, &[], &[], &t);
        assert_eq!(out[0].id, "yt:sev");
    }

    #[test]
    fn recent_history_caps_at_50() {
        let t = taste();
        for i in 0..60 {
            t.record_start(&song(&format!("r{i}"), "A"));
        }
        assert_eq!(t.recent(100).len(), HISTORY);
        assert_eq!(t.recent(1), vec!["yt:r59".to_string()]);
    }
}
