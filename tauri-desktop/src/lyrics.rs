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

// Accept only a complete sequence of timed words. Untimed fragments must
// remain visible in the original line instead of disappearing from karaoke.
fn timed_words(
    inner: &str,
    spans: &regex_lite::Regex,
    begin: i64,
    end: Option<i64>,
) -> Option<Vec<Value>> {
    let mut words = Vec::new();
    let mut cursor = 0;
    let mut previous = begin;
    let mut offset = 0;
    for cap in spans.captures_iter(inner) {
        let span = cap.get(0)?;
        if !strip_tags(&inner[cursor..span.start()]).trim().is_empty() {
            return None;
        }
        cursor = span.end();
        let content = cap.get(2)?.as_str().trim();
        if content.is_empty() {
            continue;
        }
        if content.contains('<') || content.split_whitespace().count() != 1 {
            return None;
        }
        let attributes = attrs(cap.get(1)?.as_str());
        let time = |key| time_ms(&attributes.iter().find(|(k, _)| k == key)?.1);
        let start = time("begin")?;
        let stop = time("end")?;
        if start < 0 || stop <= start || begin < 0 {
            return None;
        }
        // Relative TTML timestamps use one origin for the entire line.
        if words.is_empty() && start < begin {
            offset = begin;
        }
        let start = start.checked_add(offset)?;
        let stop = stop.checked_add(offset)?;
        if start < previous || end.is_some_and(|limit| stop > limit) {
            return None;
        }
        previous = stop;
        words.push(json!({"start": start, "end": stop, "text": content}));
    }
    strip_tags(&inner[cursor..])
        .trim()
        .is_empty()
        .then_some(words)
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
        let explicit_end = pattrs
            .iter()
            .find(|(k, _)| k == "end")
            .and_then(|(_, v)| time_ms(v));
        let words = timed_words(inner, &span_re, begin, explicit_end).unwrap_or_default();
        let end = explicit_end
            .or_else(|| words.last()?.get("end")?.as_i64())
            .unwrap_or_else(|| begin.saturating_add(5000));
        rows.push(json!({"start": begin, "end": end, "text": text, "words": words}));
    }
    rows.sort_by_key(|r| r.get("start").and_then(|x| x.as_i64()).unwrap_or(i64::MAX));
    for i in 0..rows.len() {
        let next_start = if i + 1 < rows.len() {
            rows[i + 1]
                .get("start")
                .and_then(|x| x.as_i64())
                .unwrap_or(-1)
        } else {
            -1
        };
        if next_start >= 0 {
            let cur_end = rows[i].get("end").and_then(|x| x.as_i64()).unwrap_or(-1);
            if cur_end > next_start {
                if let Some(o) = rows[i].as_object_mut() {
                    o.insert("end".into(), json!(next_start));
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
    let number = |s: &str| s.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0);
    if let Some(s) = value.strip_suffix("ms") {
        return Some(number(s)? as i64);
    }
    let mut parts = value.strip_suffix('s').unwrap_or(value).rsplit(':');
    let seconds = number(parts.next()?)?;
    let mut ms = (seconds * 1000.0).round() as i64;
    for unit in [60_000, 3_600_000] {
        let Some(part) = parts.next() else { break };
        let count = part.parse::<u32>().ok()?;
        ms = ms.checked_add(i64::from(count) * unit)?;
    }
    parts.next().is_none().then_some(ms)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_intervals_use_only_source_times() {
        let data = parse_ttml(
            r#"<p begin="1s" end="4s"><span begin="1s" end="1.25s">Bir</span> <span begin="2s" end="3s">iki</span></p>
            <p begin="4s"><span begin="0s" end="1s">Üç</span> <span begin="5s" end="6s">dört</span></p>"#,
        );
        let lines = &data["lines"];
        assert_eq!(lines[0]["words"][0]["end"], 1250);
        assert_eq!(lines[0]["words"][1]["start"], 2000);
        assert_eq!(lines[1]["words"][1]["start"], 9000);
        assert_eq!(lines[1]["end"], 10000);
    }

    #[test]
    fn incomplete_or_invalid_words_keep_the_whole_line() {
        for part in [
            r#"<span begin="2s">iki</span>"#,
            r#"<span begin="2s" end="1s">iki</span>"#,
            r#"<span begin="1s" end="3s">iki</span>"#,
            r#"<span begin="2s" end="6s">iki</span>"#,
            "iki",
        ] {
            let data = parse_ttml(&format!(
                r#"<p begin="1s" end="4s"><span begin="1s" end="2s">Bir</span> {part}</p>"#
            ));
            let line = &data["lines"][0];
            assert_eq!(line["words"], json!([]));
            assert_eq!(line["text"], "Bir iki");
            assert_eq!(line["start"], 1000);
        }
        assert!(parse_lrc("[00:01.00]Bir iki")["lines"][0]
            .get("words")
            .is_none());
    }
}
