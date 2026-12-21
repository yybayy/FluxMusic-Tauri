// Dinleme kaydı ve geçmiş (çalma geçmişi + istatistik temeli).
// Her kayıt: şarkı kimliği, başlık, sanatçı, albüm, çalma zamanı (ms) ve
// dinlenen süre (sn). Dosya: data_dir/history.json — kayıtlar en yeni en sonda,
// en fazla 2000 kayıt tutulur. Yazma yalnızca dinlenen süre biriktiğinde ya da
// flush çağrıldığında olur; normal çalma sırasında her saniye diske yazılmaz.
//
// Zaman: `at` UTC epoch ms. Günlük/haftalık sınırlar yerel saate göre
// hesaplanır (bkz. local_day_start).
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

const MAX_RECORDS: usize = 2000;
const MAX_FILE_BYTES: u64 = 2_000_000;

#[derive(Clone)]
struct Rec {
    id: String,
    title: String,
    artist: String,
    album: String,
    at: i64,
    secs: i64,
}

pub struct History {
    path: PathBuf,
    recs: Mutex<Vec<Rec>>,
    /// Şu an dinlenmekte olan parçanın birikmiş süresi (oturum içi, kayıt değil).
    open: Mutex<Option<(String, i64)>>,
    /// Son add_seconds çağrısının kimliği ve meta bilgisi (flush için).
    last_meta: Mutex<(String, String, String, String)>,
}

impl History {
    pub fn open(path: PathBuf) -> History {
        let recs = load(&path);
        History { path, recs: Mutex::new(recs), open: Mutex::new(None), last_meta: Mutex::new((String::new(), String::new(), String::new(), String::new())) }
    }

    /// Dinlenen süreyi biriktir. Aynı parçada 10 sn dolunca bir kayıt yazılır.
    pub fn add_seconds(&self, id: &str, secs: i64, title: &str, artist: &str, album: &str) {
        if id.is_empty() || secs <= 0 {
            return;
        }
        let mut open = self.open.lock().unwrap();
        { let mut m = self.last_meta.lock().unwrap(); *m = (id.to_string(), title.to_string(), artist.to_string(), album.to_string()); }
        let cur = match &mut *open {
            Some((oid, acc)) if oid == id => acc,
            other => {
                let new_acc = 0;
                *other = Some((id.to_string(), new_acc));
                &mut other.as_mut().unwrap().1
            }
        };
        *cur += secs;
        if *cur < 10 {
            return;
        }
        let total = *cur;
        *cur = 0;
        self.push(Rec {
            id: id.to_string(),
            title: title.to_string(),
            artist: artist.to_string(),
            album: album.to_string(),
            at: crate::util::now_ms(),
            secs: total,
        });
    }

    fn push(&self, r: Rec) {
        {
            let mut v = self.recs.lock().unwrap();
            match v.last_mut() {
                // 30 sn içinde aynı şarkı geldiyse ayrı kayıt açma; süresini topla.
                Some(last) if last.id == r.id && r.at - last.at <= 30_000 => {
                    last.secs += r.secs;
                    last.at = r.at;
                }
                _ => v.push(r),
            }
            if v.len() > MAX_RECORDS {
                let drop = v.len() - MAX_RECORDS;
                v.drain(..drop);
            }
        }
        {
            self.save();
        }
    }

    /// Oturum içinde biriken süreyi (parça değişti, duraklatma veya kapatma)
    /// kayda dök. 1 sn'den kısa birikimler atlanır; bu, kısaca çalınan
    /// parçaların geçmişi şişirmesini önler ama gerçek dinlemeler kaybolmaz.
    pub fn flush_open(&self) {
        let take = {
            let mut open = self.open.lock().unwrap();
            open.take()
        };
        if let Some((_id, secs)) = take {
            if secs >= 1 {
                // push içinde birleştirme mantığı çalışsın diye yeniden besle:
                // aynı parçada <10 sn birikmişse onu da kayda al.
                // (add_seconds yolu <10 sn durumunda bile yazmak isterse bunu çağırır.)
                self.push_open(_id, secs);
            }
        }
    }

    fn push_open(&self, id: String, secs: i64) {
        // open içindeki meta (başlık/sanatçı/albüm) son parçadan gelmezse
        // boş kalır; kimlik yeterli, istatistik başlıkları kütüphaneden
        // tamamlanır. Yine de çoğu durumda meta add_seconds ile beslenir.
        let meta = self.last_meta.lock().unwrap().clone();
        let (title, artist, album) = if meta.0 == id { (meta.1, meta.2, meta.3) } else { (String::new(), String::new(), String::new()) };
        self.push(Rec { id, title, artist, album, at: crate::util::now_ms(), secs });
    }

    pub fn clear(&self) {
        self.recs.lock().unwrap().clear();
        *self.open.lock().unwrap() = None;
        self.save();
    }

    /// Son çalınanlar (en yeni önce). `limit` kayıt döner.
    pub fn recent(&self, limit: usize) -> Value {
        let v = self.recs.lock().unwrap();
        let arr: Vec<Value> = v.iter().rev().take(limit).map(rec_json).collect();
        Value::Array(arr)
    }

    /// İstatistik: toplam süre, bugün ve bu haftanın süresi, en çok dinlenen
    /// şarkılar ve sanatçılar, son 7 günün günlük süreleri.
    pub fn stats(&self) -> Value {
        let now = crate::util::now_ms();
        let day_ms = 86_400_000_i64;
        let today_start = local_day_start(now);
        let week_start = today_start - 6 * day_ms;
        let v = self.recs.lock().unwrap();
        let mut total = 0_i64;
        let mut today = 0_i64;
        let mut week = 0_i64;
        let mut by_song: HashMap<String, (i64, i64, String, String, String)> = HashMap::new();
        let mut by_artist: HashMap<String, i64> = HashMap::new();
        let mut days = vec![0_i64; 7];
        for r in v.iter() {
            total += r.secs;
            if r.at >= today_start {
                today += r.secs;
            }
            if r.at >= week_start {
                week += r.secs;
                let idx = ((r.at - week_start) / day_ms) as usize;
                if idx < 7 {
                    days[idx] += r.secs;
                }
            }
            let e = by_song.entry(r.id.clone()).or_insert((0, 0, r.title.clone(), r.artist.clone(), r.album.clone()));
            e.0 += r.secs;
            e.1 += 1;
            if !r.artist.is_empty() {
                *by_artist.entry(r.artist.clone()).or_insert(0) += r.secs;
            }
        }
        let day_starts: Vec<i64> = (0..7).map(|i| week_start + i as i64 * day_ms).collect();
        let mut songs: Vec<Value> = by_song
            .into_iter()
            .map(|(id, (secs, plays, title, artist, album))| {
                json!({"id": id, "title": title, "artist": artist, "album": album, "secs": secs, "plays": plays})
            })
            .collect();
        songs.sort_by(|a, b| {
            b.get("secs").and_then(|x| x.as_i64()).cmp(&a.get("secs").and_then(|x| x.as_i64()))
        });
        songs.truncate(15);
        let mut artists: Vec<Value> = by_artist
            .into_iter()
            .map(|(artist, secs)| json!({"artist": artist, "secs": secs}))
            .collect();
        artists.sort_by(|a, b| {
            b.get("secs").and_then(|x| x.as_i64()).cmp(&a.get("secs").and_then(|x| x.as_i64()))
        });
        artists.truncate(10);
        json!({
            "totalSecs": total,
            "todaySecs": today,
            "weekSecs": week,
            "days": days,
            "dayStarts": day_starts,
            "topSongs": songs,
            "topArtists": artists,
            "count": v.len(),
        })
    }

    fn save(&self) {
        let snap: Vec<Value> = {
            let v = self.recs.lock().unwrap();
            v.iter().map(rec_json).collect()
        };
        let text = json!({"v": 1, "recs": snap}).to_string();
        if text.len() as u64 > MAX_FILE_BYTES {
            return;
        }
        crate::util::write_atomic(&self.path, text.as_bytes());
    }
}

fn rec_json(r: &Rec) -> Value {
    json!({"id": r.id, "title": r.title, "artist": r.artist, "album": r.album, "at": r.at, "secs": r.secs})
}

/// Verilen epoch ms'in ait olduğu yerel günün başlangıcı (epoch ms).
/// Windows: GetLocalTime. Diğerlerinde UTC gün başı (yerel saat yalnızca
/// Windows masaüstünde kritik; Android/Linux'ta UTC kabul edilebilir).
fn local_day_start(now_ms: i64) -> i64 {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::SYSTEMTIME;
        use windows_sys::Win32::System::SystemInformation::GetLocalTime;
        let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
        unsafe { GetLocalTime(&mut st) };
        // Subtract elapsed local time once. Adding the UTC day difference
        // again shifted the result by a day around local midnight.
        return local_midnight(now_ms, st.wHour, st.wMinute, st.wSecond, st.wMilliseconds);
    }
    #[cfg(not(windows))]
    {
        (now_ms / 86_400_000) * 86_400_000
    }
}

#[cfg(any(windows, test))]
fn local_midnight(now: i64, h: u16, m: u16, s: u16, ms: u16) -> i64 {
    now - (i64::from(h) * 3600 + i64::from(m) * 60 + i64::from(s)) * 1000 - i64::from(ms)
}

#[test]
fn local_day_can_differ_from_utc_day() {
    const HOUR: i64 = 3_600_000;
    // UTC 22:00, local 01:00 in UTC+3.
    assert_eq!(local_midnight(22 * HOUR, 1, 0, 0, 0), 21 * HOUR);
    // UTC 02:00, local 21:00 on the previous day in UTC-5.
    assert_eq!(local_midnight(26 * HOUR, 21, 0, 0, 0), 5 * HOUR);
}

fn load(path: &PathBuf) -> Vec<Rec> {
    let t = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(_) => return Vec::new(),
    };
    let v: Value = match serde_json::from_str(&t) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let arr = match v.get("recs").and_then(|x| x.as_array()) {
        Some(a) => a,
        None => return Vec::new(),
    };
    let mut out: Vec<Rec> = arr
        .iter()
        .filter_map(|o| {
            Some(Rec {
                id: o.get("id")?.as_str()?.to_string(),
                title: o.get("title").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                artist: o.get("artist").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                album: o.get("album").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                at: o.get("at").and_then(|x| x.as_i64()).unwrap_or(0),
                secs: o.get("secs").and_then(|x| x.as_i64()).unwrap_or(0),
            })
        })
        .collect();
    if out.len() > MAX_RECORDS {
        let drop = out.len() - MAX_RECORDS;
        out.drain(..drop);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> (PathBuf, History) {
        let p = std::env::temp_dir().join(format!("flux-history-test-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&p);
        (p.clone(), History::open(p))
    }

    #[test]
    fn accumulates_after_ten_seconds() {
        let (p, h) = tmp();
        h.add_seconds("yt:1", 4, "A", "X", "Alb");
        assert_eq!(h.recs.lock().unwrap().len(), 0);
        h.add_seconds("yt:1", 6, "A", "X", "Alb");
        let v = h.recs.lock().unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].secs, 10);
        assert_eq!(v[0].album, "Alb");
        drop(v);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn merge_within_thirty_seconds() {
        let (p, h) = tmp();
        h.add_seconds("yt:1", 10, "A", "X", "");
        h.add_seconds("yt:1", 10, "A", "X", "");
        let v = h.recs.lock().unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].secs, 20);
        drop(v);
        let _ = std::fs::remove_file(&p);
    }
}
