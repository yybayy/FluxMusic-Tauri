// Bilinen her şarkı ve kullanıcının listeleri (Kotlin Library).
use crate::logbook::Logbook;
use crate::thumbs::{better_thumb, fix_thumb};
use crate::util::{java_hash, now_ms, write_atomic};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::Mutex;

#[derive(Clone)]
pub struct Song {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_sec: i64,
    pub thumb: String,
    pub file: Option<String>,
    pub added_at: i64,
    pub liked: bool,
    pub played_at: i64,
    pub plays: i32,
    /// Bu parça video içerikli (YouTube müzik videosu): oynatıcıda görüntü gösterilir.
    pub video: bool,
}

impl Song {
    pub fn new(
        id: String,
        title: String,
        artist: String,
        duration_sec: i64,
        thumb: String,
    ) -> Self {
        Song {
            id,
            title,
            artist,
            album: String::new(),
            duration_sec,
            thumb,
            file: None,
            added_at: now_ms(),
            liked: false,
            played_at: 0,
            plays: 0,
            video: false,
        }
    }

    pub fn is_yt(&self) -> bool {
        self.id.starts_with("yt:")
    }
    pub fn is_sc(&self) -> bool {
        self.id.starts_with("sc:")
    }
    pub fn is_local(&self) -> bool {
        self.id.starts_with("local:")
    }
    pub fn is_remote(&self) -> bool {
        self.is_yt() || self.is_sc()
    }
    pub fn video_id(&self) -> String {
        self.id.trim_start_matches("yt:").to_string()
    }
    pub fn sc_id(&self) -> String {
        self.id.trim_start_matches("sc:").to_string()
    }
    pub fn offline(&self) -> bool {
        self.is_local()
            || self
                .file
                .as_ref()
                .map(|f| std::path::Path::new(f).exists())
                .unwrap_or(false)
    }

    pub fn to_json(&self) -> Value {
        let value = json!({
            "id": self.id, "title": self.title, "artist": self.artist, "album": self.album, "dur": self.duration_sec,
            "thumb": self.thumb, "file": self.file, "addedAt": self.added_at, "liked": self.liked,
            "playedAt": self.played_at, "plays": self.plays, "video": self.video,
        });
        #[cfg(target_os = "android")]
        let value = {
            let mut value = value;
            value["musicVideo"] = json!(self.video);
            value
        };
        value
    }

    pub fn ui_json(&self) -> Value {
        let value = json!({
            "id": self.id, "title": self.title, "artist": self.artist, "album": self.album, "dur": self.duration_sec,
            "thumb": self.thumb, "dl": self.offline(), "av": java_hash(&self.thumb), "local": self.is_local(),
            "sc": self.is_sc(), "liked": self.liked, "addedAt": self.added_at, "playedAt": self.played_at,
            "plays": self.plays, "wide": self.video,
        });
        #[cfg(target_os = "android")]
        let value = {
            let mut value = value;
            value["musicVideo"] = json!(self.video);
            value
        };
        value
    }

    pub fn from_json(o: &Value) -> Option<Song> {
        let id = o.get("id")?.as_str()?.to_string();
        let file = match o.get("file") {
            Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
            _ => None,
        };
        Some(Song {
            id,
            title: o
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("?")
                .to_string(),
            artist: o.get("artist")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            album: o.get("album").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            duration_sec: o.get("dur").and_then(|v| v.as_i64()).unwrap_or(0),
            thumb: o
                .get("thumb")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            file,
            added_at: o
                .get("addedAt")
                .and_then(|v| v.as_i64())
                .unwrap_or_else(now_ms),
            liked: o.get("liked").and_then(|v| v.as_bool()).unwrap_or(false),
            played_at: o.get("playedAt").and_then(|v| v.as_i64()).unwrap_or(0),
            plays: o.get("plays").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
            #[cfg(target_os = "android")]
            video: o.get("musicVideo").and_then(Value::as_bool).unwrap_or(false),
            #[cfg(not(target_os = "android"))]
            video: o.get("video").and_then(|v| v.as_bool()).unwrap_or(false)
                || o.get("wide").and_then(|v| v.as_bool()).unwrap_or(false)
                || ((o.get("id").and_then(|v| v.as_str()).unwrap_or("").starts_with("yt:")) && crate::thumbs::is_video_thumb(o.get("thumb").and_then(|v| v.as_str()).unwrap_or(""))),
        })
    }
}

#[derive(Clone)]
pub struct PlaylistRow {
    pub id: String,
    pub set_video_id: Option<String>,
}

impl From<String> for PlaylistRow {
    fn from(id: String) -> Self {
        Self { id, set_video_id: None }
    }
}

#[derive(Clone)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    pub rows: Vec<PlaylistRow>,
    pub created_at: i64,
    pub src: Option<String>,
    pub thumb: Option<String>,
}

impl Playlist {
    pub fn ids(&self) -> Vec<&str> {
        self.rows.iter().map(|r| r.id.as_str()).collect()
    }

    pub fn remove_row(&mut self, index: usize, id: &str, set_id: &str) -> Option<PlaylistRow> {
        let row = self.rows.get(index)?;
        if row.id != id || row.set_video_id.as_deref().unwrap_or_default() != set_id {
            return None; // The open sheet may predate a background sync.
        }
        if set_id.is_empty()
            && self.src.as_deref().is_some_and(|s| s.starts_with("yt:") && s != "yt:LM")
            && self.rows.iter().filter(|r| r.id == id).nth(1).is_some()
        {
            return None; // Never guess which duplicate a video-only edit would remove.
        }
        Some(self.rows.remove(index))
    }

    pub fn to_json(&self) -> Value {
        let mut value = json!({
            "id": self.id, "name": self.name, "songs": self.ids(), "createdAt": self.created_at,
            "src": self.src, "thumb": self.thumb,
        });
        if self.rows.iter().any(|r| r.set_video_id.is_some()) {
            value["setVideoIds"] = json!(self.rows.iter().map(|r| &r.set_video_id).collect::<Vec<_>>());
        }
        value
    }
    pub fn from_json(o: &Value) -> Option<Playlist> {
        let id = o.get("id")?.as_str()?.to_string();
        let songs = o.get("songs").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let sets = o.get("setVideoIds").and_then(Value::as_array).filter(|a| a.len() == songs.len());
        let rows = songs.iter().enumerate().filter_map(|(i, song)| {
            Some(PlaylistRow {
                id: song.as_str()?.to_owned(),
                set_video_id: sets.and_then(|a| a[i].as_str()).filter(|s| !s.trim().is_empty()).map(str::to_owned),
            })
        }).collect();
        let opt = |k: &str| {
            o.get(k)
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
        };
        Some(Playlist {
            id,
            name: o
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("liste")
                .to_string(),
            rows,
            created_at: o.get("createdAt").and_then(|v| v.as_i64()).unwrap_or(0),
            src: opt("src"),
            thumb: opt("thumb"),
        })
    }
}

pub struct Library {
    songs: Mutex<HashMap<String, Song>>,
    lists: Mutex<Vec<Playlist>>,
    store: PathBuf,
    pub music_dir: Mutex<PathBuf>,
    pub art_dir: PathBuf,
    pub cover_dir: PathBuf,
    pub rev: AtomicI64,
    rng: AtomicU64,
}

impl Library {
    pub fn init(dir: &PathBuf, dl_dir: &str, log: &Logbook) -> Library {
        let music = if !dl_dir.is_empty() && std::path::Path::new(dl_dir).is_dir() {
            PathBuf::from(dl_dir)
        } else {
            let p = dir.join("music");
            let _ = std::fs::create_dir_all(&p);
            p
        };
        let art = dir.join("art");
        let _ = std::fs::create_dir_all(&art);
        let cover = dir.join("covers");
        let _ = std::fs::create_dir_all(&cover);
        let lib = Library {
            songs: Mutex::new(HashMap::new()),
            lists: Mutex::new(Vec::new()),
            store: dir.join("library.json"),
            music_dir: Mutex::new(music),
            art_dir: art,
            cover_dir: cover,
            rev: AtomicI64::new(0),
            rng: AtomicU64::new(now_ms() as u64 ^ 0x9E3779B97F4A7C15),
        };
        lib.load(log);
        lib
    }

    fn load(&self, log: &Logbook) {
        let txt = match std::fs::read_to_string(&self.store) {
            Ok(t) => t,
            Err(_) => return,
        };
        let o: Value = match serde_json::from_str(&txt) {
            Ok(v) => v,
            Err(e) => {
                log.add("ERR", &format!("kitaplık okunamadı: {e}"));
                let _ = std::fs::copy(
                    &self.store,
                    self.store.with_file_name("library.broken.json"),
                );
                return;
            }
        };
        let mut backfill = false;
        if let Some(a) = o.get("songs").and_then(|v| v.as_array()) {
            let mut songs = self.songs.lock().unwrap();
            for it in a {
                if let Some(mut s) = Song::from_json(it) {
                    let fixed = fix_thumb(&s.thumb);
                    if fixed != s.thumb {
                        let _ = std::fs::remove_file(self.art_file(&s.id));
                        s.thumb = fixed;
                    }
                    let upgraded = crate::thumbs::upscale(&s.thumb);
                    if upgraded != s.thumb {
                        let _ = std::fs::remove_file(self.art_file(&s.id));
                        s.thumb = upgraded;
                        backfill = true;
                    }
                    // Eski kayıtta bayrak yoksa video kapak adresinden türet;
                    // bir kez işaretleyip diske yaz ki açılışlar tekrar bakmasın.
                    #[cfg(not(target_os = "android"))]
                    if s.is_yt() && !s.video && crate::thumbs::is_video_thumb(&s.thumb) {
                        s.video = true;
                        backfill = true;
                    }
                    songs.insert(s.id.clone(), s);
                }
            }
        }
        if let Some(a) = o.get("playlists").and_then(|v| v.as_array()) {
            let mut lists = self.lists.lock().unwrap();
            for it in a {
                if let Some(p) = Playlist::from_json(it) {
                    lists.push(p);
                }
            }
        }
        if backfill {
            self.changed();
        }
    }

    fn changed(&self) {
        self.rev.fetch_add(1, Ordering::SeqCst);
        let snapshot = {
            let songs = self.songs.lock().unwrap();
            let lists = self.lists.lock().unwrap();
            let sarr: Vec<Value> = songs.values().map(|s| s.to_json()).collect();
            let larr: Vec<Value> = lists.iter().map(|p| p.to_json()).collect();
            json!({"songs": sarr, "playlists": larr}).to_string()
        };
        write_atomic(&self.store, snapshot.as_bytes());
    }

    pub fn get(&self, id: &str) -> Option<Song> {
        self.songs.lock().unwrap().get(id).cloned()
    }

    pub fn all(&self) -> Vec<Song> {
        self.songs.lock().unwrap().values().cloned().collect()
    }

    fn merge(old: Option<&Song>, s0: &Song) -> Song {
        let mut s = s0.clone();
        if s.is_yt() {
            s.thumb = fix_thumb(&s.thumb);
        }
        match old {
            None => s,
            Some(old) => {
                let thumb = better_thumb(&old.thumb, &s.thumb);
                Song {
                    title: if s.title.is_empty() {
                        old.title.clone()
                    } else {
                        s.title.clone()
                    },
                    artist: if s.artist.is_empty() {
                        old.artist.clone()
                    } else {
                        s.artist.clone()
                    },
                    duration_sec: if s.duration_sec > 0 {
                        s.duration_sec
                    } else {
                        old.duration_sec
                    },
                    thumb,
                    #[cfg(target_os = "android")]
                    video: s.video,
                    #[cfg(not(target_os = "android"))]
                    video: old.video || s.video,
                    file: old.file.clone().or_else(|| s.file.clone()),
                    ..old.clone()
                }
            }
        }
    }

    pub fn upsert_all(&self, list: Vec<Song>) -> Vec<Song> {
        let mut out = Vec::with_capacity(list.len());
        {
            let mut songs = self.songs.lock().unwrap();
            for s in &list {
                let old = songs.get(&s.id).cloned();
                let merged = Self::merge(old.as_ref(), s);
                if let Some(o) = &old {
                    if o.thumb != merged.thumb {
                        let _ = std::fs::remove_file(self.art_file(&s.id));
                    }
                }
                songs.insert(merged.id.clone(), merged.clone());
                out.push(merged);
            }
        }
        self.changed();
        out
    }

    pub fn upsert(&self, s: Song) -> Song {
        self.upsert_all(vec![s]).into_iter().next().unwrap()
    }

    pub fn set_file(&self, id: &str, path: Option<&str>) {
        {
            let mut songs = self.songs.lock().unwrap();
            if let Some(s) = songs.get_mut(id) {
                s.file = path.map(|p| p.to_string());
            }
        }
        self.changed();
    }

    pub fn set_liked(&self, id: &str, liked: bool) {
        {
            let mut songs = self.songs.lock().unwrap();
            if let Some(s) = songs.get_mut(id) {
                s.liked = liked;
            }
        }
        self.changed();
    }

    pub fn mark_played(&self, id: &str) {
        self.mark_played_nowrite(id);
        self.changed();
    }

    /// Sadece bellek içi sayaçları artır; kitaplığı diske yazma.
    /// Çalma yolunda gecikme yapmasın diye `load()` bunu kullanır; kalıcı
    /// yazma sonraki `changed()` çağrısında (iliştirme/sıra değişimi) topluca olur.
    pub fn mark_played_nowrite(&self, id: &str) {
        let mut songs = self.songs.lock().unwrap();
        if let Some(s) = songs.get_mut(id) {
            s.played_at = now_ms();
            s.plays += 1;
        }
    }

    pub fn delete_download(&self, id: &str) {
        let s = match self.get(id) {
            Some(s) => s,
            None => return,
        };
        if s.is_remote() {
            if let Some(f) = &s.file {
                let _ = std::fs::remove_file(f);
            }
            self.set_file(id, None);
        }
    }

    pub fn forget(&self, id: &str) {
        self.delete_download(id);
        {
            let mut songs = self.songs.lock().unwrap();
            songs.remove(id);
            let mut lists = self.lists.lock().unwrap();
            for p in lists.iter_mut() {
                p.rows.retain(|r| r.id != id);
            }
        }
        self.changed();
    }

    pub fn replace_local(&self, found: Vec<Song>) -> i64 {
        {
            let mut songs = self.songs.lock().unwrap();
            let ids: std::collections::HashSet<&String> = found.iter().map(|s| &s.id).collect();
            songs.retain(|k, _| !k.starts_with("local:") || ids.contains(k));
        }
        let n = found.len() as i64;
        self.upsert_all(found);
        n
    }

    pub fn used_bytes(&self) -> i64 {
        self.all()
            .into_iter()
            .filter(|s| s.is_remote())
            .map(|s| {
                s.file
                    .map(|f| std::fs::metadata(f).map(|m| m.len() as i64).unwrap_or(0))
                    .unwrap_or(0)
            })
            .sum()
    }

    pub fn set_music_dir(&self, dir: PathBuf) -> Result<(), String> {
        if !dir.is_dir() {
            std::fs::create_dir_all(&dir).map_err(|_| format!("klasör oluşturulamadı: {dir:?}"))?;
        }
        *self.music_dir.lock().unwrap() = dir;
        self.rev.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    pub fn playlists(&self) -> Vec<Playlist> {
        self.lists.lock().unwrap().clone()
    }

    pub fn playlist(&self, id: &str) -> Option<Playlist> {
        self.lists
            .lock()
            .unwrap()
            .iter()
            .find(|p| p.id == id)
            .cloned()
    }

    fn new_id(&self) -> String {
        // 8 karakterli rastgele kimlik (UUID yerine basit sayaç+rastgele).
        let n = self.rng.fetch_add(0x9E3779B97F4A7C15, Ordering::SeqCst);
        let mut h: u64 = n;
        h ^= h >> 33;
        h = h.wrapping_mul(0xff51afd7ed558ccd);
        h ^= h >> 33;
        format!("{:08x}", (h & 0xFFFFFFFF) as u32)
    }

    pub fn create_playlist(&self, name: &str, ids: Vec<String>) -> String {
        let id = self.new_id();
        {
            let mut lists = self.lists.lock().unwrap();
            lists.push(Playlist {
                id: id.clone(),
                name: if name.trim().is_empty() {
                    "liste".into()
                } else {
                    name.to_string()
                },
                rows: ids.into_iter().map(Into::into).collect(),
                created_at: now_ms(),
                src: None,
                thumb: None,
            });
        }
        self.changed();
        id
    }

    pub fn set_thumb_by_src(&self, src: &str, thumb: &str) {
        let mut changed_any = false;
        {
            let mut lists = self.lists.lock().unwrap();
            if let Some(p) = lists.iter_mut().find(|p| p.src.as_deref() == Some(src)) {
                if p.thumb.as_deref() != Some(thumb) {
                    p.thumb = Some(thumb.to_string());
                    changed_any = true;
                }
            }
        }
        if changed_any {
            self.changed();
        }
    }

    pub fn cover_version(&self, p: &Playlist) -> String {
        let f = self.cover_file(&p.id);
        let mt = std::fs::metadata(&f).and_then(|m| m.modified()).ok();
        let ts = mt
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        format!("{}-{}", ts, p.thumb.as_deref().map(java_hash).unwrap_or(0))
    }

    pub fn sync_playlist(
        &self,
        src: &str,
        name: Option<&str>,
        ids: Vec<String>,
        thumb: Option<&str>,
    ) -> String {
        self.sync_rows(src, name, ids.into_iter().map(Into::into).collect(), thumb)
    }

    pub fn sync_rows(
        &self,
        src: &str,
        name: Option<&str>,
        rows: Vec<PlaylistRow>,
        thumb: Option<&str>,
    ) -> String {
        let id = {
            let mut lists = self.lists.lock().unwrap();
            if let Some(p) = lists.iter_mut().find(|p| p.src.as_deref() == Some(src)) {
                if let Some(n) = name {
                    if !n.trim().is_empty() {
                        p.name = n.to_string();
                    }
                }
                p.rows = rows;
                if thumb.is_some() {
                    p.thumb = thumb.map(|s| s.to_string());
                }
                p.id.clone()
            } else {
                let nid = {
                    let n = self.rng.fetch_add(0x9E3779B97F4A7C15, Ordering::SeqCst);
                    format!("{:08x}", (n & 0xFFFFFFFF) as u32)
                };
                lists.push(Playlist {
                    id: nid.clone(),
                    name: name.unwrap_or("liste").to_string(),
                    rows,
                    created_at: now_ms(),
                    src: Some(src.to_string()),
                    thumb: thumb.map(|s| s.to_string()),
                });
                nid
            }
        };
        self.changed();
        id
    }

    /// editPlaylist: block None döndürürse liste silinir.
    pub fn edit_playlist<F: FnOnce(&mut Playlist) -> bool>(&self, id: &str, f: F) {
        {
            let mut lists = self.lists.lock().unwrap();
            if let Some(pos) = lists.iter().position(|p| p.id == id) {
                let keep = f(&mut lists[pos]);
                if !keep {
                    lists.remove(pos);
                }
            } else {
                return;
            }
        }
        self.changed();
    }

    pub fn cover_file(&self, pid: &str) -> PathBuf {
        self.cover_dir
            .join(format!("{}.jpg", pid.replace('/', "_")))
    }

    pub fn bump(&self) {
        self.rev.fetch_add(1, Ordering::SeqCst);
    }

    pub fn art_file(&self, id: &str) -> PathBuf {
        self.art_dir.join(format!(
            "{}.jpg",
            id.replace(':', "_").replace('/', "_").replace('\\', "_")
        ))
    }
}

/// Yardımcı: JSON nesnesi kur.
pub fn obj() -> Map<String, Value> {
    Map::new()
}
