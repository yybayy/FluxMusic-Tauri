// Şarkı sözü arama (Kotlin Lyrics). Sağlayıcı sırası Prefs.lyricsProviders'tan gelir.
use crate::ctx::App;
use crate::net;
use serde_json::{json, Value};

struct Provider {
    id: &'static str,
    name: &'static str,
}

const PROVIDERS: [Provider; 4] = [
    Provider {
        id: "better",
        name: "Better Lyrics",
    },
    Provider {
        id: "unison",
        name: "Unison",
    },
    Provider {
        id: "lrclib",
        name: "LRCLIB",
    },
    Provider {
        id: "youtube",
        name: "YouTube captions",
    },
];

async fn get(url: &str) -> Option<String> {
    let r = net::client()
        .get(url)
        .header("User-Agent", "FluxTube/1.0 (lyrics lookup)")
        .send()
        .await
        .ok()?;
    if !r.status().is_success() {
        return None;
    }
    r.text().await.ok()
}

fn q(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
}

async fn better(title: &str, artist: &str, duration_ms: i64) -> Option<Value> {
    let mut url = format!(
        "https://api.betterlyrics.org/getLyrics?s={}&a={}",
        q(title),
        q(artist)
    );
    if duration_ms > 0 {
        url.push_str(&format!("&d={}", duration_ms / 1000));
    }
    let body = get(&url).await?;
    let v: Value = serde_json::from_str(&body).ok()?;
    let ttml = v
        .get("ttml")
        .and_then(|x| x.as_str())
        .filter(|s| !s.trim().is_empty())?;
    Some(parse_ttml(ttml))
}

async fn unison(id: &str, title: &str, artist: &str) -> Option<Value> {
    let mut url = format!(
        "https://unison.betterlyrics.org/lyrics?song={}&artist={}",
        q(title),
        q(artist)
    );
    if let Some(v) = id.strip_prefix("yt:") {
        url.push_str(&format!("&v={}", q(v)));
    }
    let body = get(&url).await?;
    let root: Value = serde_json::from_str(&body).ok()?;
    let data = root.get("data").cloned().unwrap_or(root);
    let ttml = data
        .get("lyrics")
        .and_then(|x| x.as_str())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            data.get("ttml")
                .and_then(|x| x.as_str())
                .filter(|s| !s.trim().is_empty())
        })?;
    let mut parsed = parse_ttml(ttml);
    if let Some(sub) = data.get("submitter") {
        if let Some(obj) = parsed.as_object_mut() {
            let name = sub
                .get("displayName")
                .and_then(|x| x.as_str())
                .unwrap_or("");
            obj.insert("creditName".into(), json!(name));
            if let Some(k) = sub
                .get("keyId")
                .and_then(|x| x.as_str())
                .filter(|s| !s.is_empty())
            {
                obj.insert(
                    "creditCurator".into(),
                    json!(format!("https://unison.betterlyrics.org/curator/{k}")),
                );
            }
        }
    }
    Some(parsed)
}

async fn lrclib(title: &str, artist: &str, duration_ms: i64) -> Option<Value> {
    let mut url = format!(
        "https://lrclib.net/api/get?track_name={}&artist_name={}",
        q(title),
        q(artist)
    );
    if duration_ms > 0 {
        url.push_str(&format!("&duration={}", duration_ms / 1000));
    }
    let body = get(&url).await?;
    let root: Value = serde_json::from_str(&body).ok()?;
    let synced = root
        .get("syncedLyrics")
        .and_then(|x| x.as_str())
        .filter(|s| !s.trim().is_empty());
    let plain = root
        .get("plainLyrics")
        .and_then(|x| x.as_str())
        .filter(|s| !s.trim().is_empty());
    if let Some(s) = synced {
        return Some(parse_lrc(s));
    }
    if let Some(p) = plain {
        let lines: Vec<Value> = p
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| json!({"start": -1, "end": -1, "text": l}))
            .collect();
        return Some(json!({"synced": false, "lines": lines}));
    }
    None
}

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
static LYRICS_CACHE: OnceLock<Mutex<HashMap<String, Value>>> = OnceLock::new();
fn lyrics_cache() -> &'static Mutex<HashMap<String, Value>> {
    LYRICS_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub async fn fetch(app: &App, id: &str, title: &str, artist: &str, duration_ms: i64) -> Value {
    if app.prefs.get("lyricsEnabled") != "true" {
        return empty("Lyrics are disabled");
    }
    // Önbellek: aynı şarkı için tekrar istek yapma.
    {
        let c = lyrics_cache().lock().unwrap();
        if let Some(v) = c.get(id) {
            return v.clone();
        }
    }
    let result = fetch_uncached(app, id, title, artist, duration_ms).await;
    {
        let mut c = lyrics_cache().lock().unwrap();
        if c.len() >= 256 {
            c.clear();
        }
        c.insert(id.to_string(), result.clone());
    }
    result
}

async fn fetch_uncached(app: &App, id: &str, title: &str, artist: &str, duration_ms: i64) -> Value {
    if app.prefs.get("lyricsEnabled") != "true" {
        return empty("Lyrics are disabled");
    }
    let configured: Option<Value> = serde_json::from_str(&app.prefs.get("lyricsProviders")).ok();
    let tried: Vec<String> = match &configured {
        Some(Value::Array(a)) => a
            .iter()
            .filter(|it| it.get("enabled").and_then(|x| x.as_bool()).unwrap_or(true))
            .filter_map(|it| it.get("id").and_then(|x| x.as_str()).map(|s| s.to_string()))
            .filter(|key| PROVIDERS.iter().any(|p| p.id == key))
            .collect(),
        _ => PROVIDERS.iter().map(|p| p.id.to_string()).collect(),
    };
    for key in tried {
        let provider = match PROVIDERS.iter().find(|p| p.id == key) {
            Some(p) => p,
            None => continue,
        };
        let found = match key.as_str() {
            "better" => better(title, artist, duration_ms).await,
            "unison" => unison(id, title, artist).await,
            "lrclib" => lrclib(title, artist, duration_ms).await,
            "youtube" => {
                if let Some(v) = id.strip_prefix("yt:") {
                    crate::ytmusic::caption_lyrics(app, v).await
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(mut found) = found {
            let has_lines = found
                .get("lines")
                .and_then(|x| x.as_array())
                .map(|a| !a.is_empty())
                .unwrap_or(false);
            if has_lines {
                if let Some(obj) = found.as_object_mut() {
                    obj.insert("provider".into(), json!(provider.id));
                    obj.insert("providerName".into(), json!(provider.name));
                }
                if provider.id == "unison" {
                    if let Some(v) = id.strip_prefix("yt:") {
                        if let Some(obj) = found.as_object_mut() {
                            obj.insert(
                                "creditUrl".into(),
                                json!(format!("https://unison.betterlyrics.org/song/{v}")),
                            );
                        }
                    }
                }
                return found;
            }
        }
    }
    empty("No lyrics found")
}

fn lrc_re() -> regex_lite::Regex {
    regex_lite::Regex::new(r"\[(\d{1,2}):(\d{2})(?:[.:](\d{1,3}))?\]").unwrap()
}

pub fn parse_lrc(raw: &str) -> Value {
    let re = lrc_re();
    let mut rows: Vec<(i64, String)> = Vec::new();
    for line in raw.lines() {
        let text = re.replace_all(line, "").trim().to_string();
        if text.is_empty() {
            continue;
        }
        for cap in re.captures_iter(line) {
            let mm: i64 = cap
                .get(1)
                .and_then(|m| m.as_str().parse().ok())
                .unwrap_or(0);
            let ss: i64 = cap
                .get(2)
                .and_then(|m| m.as_str().parse().ok())
                .unwrap_or(0);
            let mut frac_s = cap
                .get(3)
                .map(|m| m.as_str().to_string())
                .unwrap_or_default();
            while frac_s.len() < 3 {
                frac_s.push('0');
            }
            let frac_v: i64 = frac_s.get(0..3).unwrap_or("0").parse().unwrap_or(0);
            rows.push(((mm * 60 + ss) * 1000 + frac_v, text.clone()));
        }
    }
    rows.sort_by_key(|r| r.0);
    let lines: Vec<Value> = rows
        .iter()
        .enumerate()
        .map(|(i, (at, text))| {
            let end = rows.get(i + 1).map(|r| r.0).unwrap_or(at + 5000);
            json!({"start": at, "end": end, "text": text})
        })
        .collect();
    json!({"synced": !rows.is_empty(), "lines": lines})
}

fn attr_re() -> regex_lite::Regex {
    regex_lite::Regex::new(r#"([a-zA-Z0-9:_-]+)\s*=\s*"([^"]*)""#).unwrap()
}

fn attrs(s: &str) -> Vec<(String, String)> {
    attr_re()
        .captures_iter(s)
        .filter_map(|c| {
            let k = c.get(1)?.as_str().to_string();
            let v = c.get(2)?.as_str().to_string();
            Some((k, v))
        })
        .collect()
}

fn strip_tags(s: &str) -> String {
    regex_lite::Regex::new(r"<[^>]*>")
        .unwrap()
        .replace_all(s, "")
        .to_string()
}

pub fn parse_ttml(raw: &str) -> Value {
    let p_re = regex_lite::Regex::new(r"(?s)<p\b([^>]*)>(.*?)</p>").unwrap();
    let span_re = regex_lite::Regex::new(r"(?s)<span\b([^>]*)>(.*?)</span>").unwrap();
    let ws_re = regex_lite::Regex::new(r"\s+").unwrap();
    let mut rows: Vec<Value> = Vec::new();
    for cap in p_re.captures_iter(raw) {
        let pattrs = attrs(cap.get(1).map(|m| m.as_str()).unwrap_or(""));
        let inner = cap.get(2).map(|m| m.as_str()).unwrap_or("");
        let text = ws_re
            .replace_all(&strip_tags(inner), " ")
            .trim()
            .to_string();
        if text.is_empty() {
            continue;
        }
        let begin = pattrs
            .iter()
            .find(|(k, _)| k == "begin")
            .and_then(|(_, v)| time_ms(v))
            .unwrap_or(-1);
        let end = pattrs
            .iter()
            .find(|(k, _)| k == "end")
            .and_then(|(_, v)| time_ms(v))
            .unwrap_or(begin + 5000);
        let mut words: Vec<Value> = Vec::new();
        for scap in span_re.captures_iter(inner) {
            let sattrs = attrs(scap.get(1).map(|m| m.as_str()).unwrap_or(""));
            let w = scap
                .get(2)
                .map(|m| strip_tags(m.as_str()))
                .unwrap_or_default()
                .trim()
                .to_string();
            let mut start = match sattrs
                .iter()
                .find(|(k, _)| k == "begin")
                .and_then(|(_, v)| time_ms(v))
            {
                Some(x) => x,
                None => continue,
            };
            let mut stop = sattrs
                .iter()
                .find(|(k, _)| k == "end")
                .and_then(|(_, v)| time_ms(v))
                .unwrap_or(start + 300);
            if begin > 0 && start < begin {
                start += begin;
                stop += begin;
            }
            if !w.is_empty() {
                words.push(json!({"start": start, "end": stop, "text": w}));
            }
        }
        rows.push(json!({"start": begin, "end": end, "text": text, "words": words}));
    }
    rows.sort_by_key(|r| r.get("start").and_then(|x| x.as_i64()).unwrap_or(i64::MAX));
    for i in 0..rows.len() {
        let next_start = if i + 1 < rows.len() {
            rows[i + 1].get("start").and_then(|x| x.as_i64()).unwrap_or(-1)
        } else { -1 };
        if next_start >= 0 {
            let cur_end = rows[i].get("end").and_then(|x| x.as_i64()).unwrap_or(-1);
            if cur_end > next_start {
                if let Some(o) = rows[i].as_object_mut() {
                    // Kelime sonları da satır sonuna taşmasın.
                    o.insert("end".into(), json!(next_start));
                }
                if let Some(words) = rows[i].get_mut("words").and_then(|w| w.as_array_mut()) {
                    for w in words.iter_mut() {
                        if let Some(e) = w.get("end").and_then(|x| x.as_i64()) {
                            if e > next_start {
                                if let Some(wo) = w.as_object_mut() {
                                    wo.insert("end".into(), json!(next_start));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let synced = rows
        .iter()
        .any(|r| r.get("start").and_then(|x| x.as_i64()).unwrap_or(-1) >= 0);
    json!({"synced": synced, "lines": rows})
}

fn time_ms(v: &str) -> Option<i64> {
    let value = v.trim();
    if let Some(s) = value.strip_suffix("ms") {
        return s.parse::<f64>().ok().map(|f| f as i64);
    }
    let s = value.strip_suffix('s').unwrap_or(value);
    if s.is_empty() {
        return None;
    }
    if s.contains(':') {
        let parts: Vec<&str> = s.split(':').collect();
        let sec = parts.last()?.parse::<f64>().ok()?;
        return match parts.len() {
            2 => Some(parts[0].parse::<i64>().ok()? * 60_000 + (sec * 1000.0) as i64),
            3 => Some(
                parts[0].parse::<i64>().ok()? * 3_600_000
                    + parts[1].parse::<i64>().ok()? * 60_000
                    + (sec * 1000.0) as i64,
            ),
            _ => None,
        };
    }
    s.parse::<f64>().ok().map(|f| (f * 1000.0) as i64)
}

fn empty(reason: &str) -> Value {
    json!({"synced": false, "reason": reason, "lines": []})
}

pub fn provider_info() -> Value {
    let arr: Vec<Value> = PROVIDERS
        .iter()
        .map(|p| json!({"id": p.id, "name": p.name, "site": site_of(p.id)}))
        .collect();
    Value::Array(arr)
}

fn site_of(id: &str) -> &'static str {
    match id {
        "better" => "https://betterlyrics.org",
        "unison" => "https://unison.betterlyrics.org",
        "lrclib" => "https://lrclib.net",
        _ => "https://music.youtube.com",
    }
}
