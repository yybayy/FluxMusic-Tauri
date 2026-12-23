// Şarkı sözü arama (Kotlin Lyrics). Sağlayıcı sırası Prefs.lyricsProviders'tan gelir.
use crate::ctx::App;
use crate::net;
use serde_json::{json, Value};

struct Provider {
    id: &'static str,
    name: &'static str,
}

const PROVIDERS: [Provider; 6] = [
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
    Provider {
        id: "lrcred",
        name: "lrc.red",
    },
    Provider {
        id: "kugou",
        name: "KuGou",
    },
];

async fn get(url: &str) -> Option<String> {
    let r = net::client()
        .get(url)
        .timeout(std::time::Duration::from_secs(8))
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

fn normalized(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn recording<'a>(
    hits: &'a [Value],
    title: &str,
    artist: &str,
    ms: i64,
    kugou: bool,
) -> Option<&'a Value> {
    let title = normalized(title);
    let artist = normalized(artist);
    let (song, singer, scale) = if kugou {
        ("song", "singer", 1.0)
    } else {
        ("title", "artist", 1000.0)
    };
    hits.iter()
        .filter_map(|hit| {
            let name = normalized(hit[song].as_str()?);
            let who = normalized(hit[singer].as_str().unwrap_or_default());
            if title.is_empty()
                || name != title
                || (!artist.is_empty()
                    && (who.is_empty() || !(artist.contains(&who) || who.contains(&artist))))
            {
                return None;
            }
            let length = hit["duration"]
                .as_f64()
                .or_else(|| hit["duration"].as_str()?.parse().ok())
                .unwrap_or(0.0)
                * scale;
            let diff = if ms > 0 && length > 0.0 {
                (length - ms as f64).abs()
            } else {
                3000.0
            };
            (diff <= 3000.0).then_some((diff as u64, hit))
        })
        .min_by_key(|x| x.0)
        .map(|x| x.1)
}

async fn lrc_red(title: &str, artist: &str, ms: i64) -> Option<Value> {
    let query = q(format!("{title} {artist}").trim());
    let response: Value =
        serde_json::from_str(&get(&format!("https://lrc.red/search.json?q={query}")).await?)
            .ok()?;
    let hit = recording(response["hits"].as_array()?, title, artist, ms, false)?;
    let code = hit["isrc"].as_str()?;
    if code.len() != 12 || !code.bytes().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some(parse_ttml(
        &get(&format!("https://lrc.red/s/{code}.ttml")).await?,
    ))
}

async fn kugou(title: &str, artist: &str, ms: i64) -> Option<Value> {
    let query = q(format!("{artist} {title}").trim());
    let search = "https://lyrics.kugou.com/search?ver=1&man=yes&client=pc";
    let songs=format!("https://mobileservice.kugou.com/api/v3/search/song?version=9108&plat=0&pagesize=8&showtype=0&keyword={query}");
    let catalog = get(&songs)
        .await
        .and_then(|s| serde_json::from_str::<Value>(&s).ok());
    let hash = catalog
        .as_ref()
        .and_then(|v| v["data"]["info"].as_array())
        .and_then(|songs| {
            songs.iter().find(|song| {
                ms <= 0
                    || song["duration"]
                        .as_f64()
                        .is_some_and(|d| (d * 1000.0 - ms as f64).abs() <= 3000.0)
            })
        })
        .and_then(|song| song["hash"].as_str());
    let mut url = format!("{search}&keyword={query}");
    if ms > 0 {
        url.push_str(&format!("&duration={ms}"));
    }
    let mut hit = None;
    for request in hash
        .map(|h| format!("{search}&hash={}", q(h)))
        .into_iter()
        .chain([url])
    {
        if let Some(response) = get(&request)
            .await
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        {
            hit = response["candidates"]
                .as_array()
                .and_then(|a| recording(a, title, artist, ms, true))
                .cloned();
            if hit.is_some() {
                break;
            }
        }
    }
    let hit = hit?;
    let id = q(hit["id"].as_str()?);
    let key = q(hit["accesskey"].as_str()?);
    let url=format!("https://lyrics.kugou.com/download?fmt=lrc&charset=utf8&client=pc&ver=1&id={id}&accesskey={key}");
    let data: Value = serde_json::from_str(&get(&url).await?).ok()?;
    decode_kugou(data["content"].as_str()?)
}

fn decode_kugou(content: &str) -> Option<Value> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(content.trim())
        .ok()?;
    let raw = String::from_utf8(bytes).ok()?;
    if raw.contains("纯音乐，请欣赏") {
        return None;
    }
    Some(parse_lrc(&raw))
}

fn source_order(config: &str, source: &str) -> Vec<String> {
    if !source.is_empty() {
        return PROVIDERS
            .iter()
            .filter(|p| p.id == source)
            .map(|p| p.id.to_owned())
            .collect();
    }
    let configured: Option<Value> = serde_json::from_str(config).ok();
    match &configured {
        Some(Value::Array(a)) => a
            .iter()
            .filter(|it| it.get("enabled").and_then(|x| x.as_bool()).unwrap_or(true))
            .filter_map(|it| it.get("id").and_then(|x| x.as_str()).map(|s| s.to_string()))
            .filter(|key| PROVIDERS.iter().any(|p| p.id == key))
            .collect(),
        _ => PROVIDERS[..4].iter().map(|p| p.id.to_string()).collect(),
    }
}

pub async fn fetch(
    app: &App,
    id: &str,
    title: &str,
    artist: &str,
    duration_ms: i64,
    source: &str,
    refresh: bool,
) -> Value {
    if app.prefs.get("lyricsEnabled") != "true" {
        return empty("Lyrics are disabled");
    }
    let tried = source_order(&app.prefs.get("lyricsProviders"), source);
    let cache_key = json!([id, tried]).to_string();
    if !refresh {
        if let Some(v) = lyrics_cache().lock().unwrap().get(&cache_key) {
            return v.clone();
        }
    }
    let result = fetch_uncached(app, id, title, artist, duration_ms, tried).await;
    let mut cache = lyrics_cache().lock().unwrap();
    if result["lines"].as_array().is_some_and(|a| !a.is_empty()) {
        if cache.len() >= 256 {
            cache.clear();
        }
        cache.insert(cache_key, result.clone());
    } else {
        cache.remove(&cache_key);
    }
    result
}

async fn fetch_uncached(
    app: &App,
    id: &str,
    title: &str,
    artist: &str,
    duration_ms: i64,
    tried: Vec<String>,
) -> Value {
    for key in tried {
        let provider = match PROVIDERS.iter().find(|p| p.id == key) {
            Some(p) => p,
            None => continue,
        };
        let found = match key.as_str() {
            "better" => better(title, artist, duration_ms).await,
            "unison" => unison(id, title, artist).await,
            "lrclib" => lrclib(title, artist, duration_ms).await,
            "lrcred" => lrc_red(title, artist, duration_ms).await,
            "kugou" => kugou(title, artist, duration_ms).await,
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

// Apple TTML stores Latin readings separately from timed text. Match by key, never by index.
fn readings(raw: &str) -> HashMap<String, String> {
    let mut result = HashMap::new();
    if !raw.contains("transliteration") {
        return result;
    }
    let groups =
        regex_lite::Regex::new(r"(?s)<transliteration\b([^>]*)>(.*?)</transliteration>").unwrap();
    let entries = regex_lite::Regex::new(r"(?s)<text\b([^>]*)>(.*?)</text>").unwrap();
    for group in groups.captures_iter(raw) {
        if !attrs(&group[1]).iter().any(|(k, v)| {
            k.ends_with("lang") && v.to_ascii_lowercase().split('-').any(|s| s == "latn")
        }) {
            continue;
        }
        for entry in entries.captures_iter(&group[2]) {
            if let Some((_, key)) = attrs(&entry[1]).into_iter().find(|(k, _)| k == "for") {
                let value = strip_tags(&entry[2])
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                if !value.is_empty() {
                    result.entry(key).or_insert(value);
                }
            }
        }
    }
    result
}

pub fn parse_ttml(raw: &str) -> Value {
    let latin = readings(raw);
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
        let mut row = json!({"start": begin, "end": end, "text": text, "words": words});
        if text.chars().any(|c|matches!(c,'\u{3040}'..='\u{30ff}'|'\u{3400}'..='\u{9fff}'|'\u{ac00}'..='\u{d7af}'|'\u{1100}'..='\u{11ff}')){
            if let Some(value)=pattrs.iter().filter(|(k,_)|k=="key" || k.ends_with(":key")).find_map(|(_,v)|latin.get(v)){
                if value!=&text {row["reading"]=json!(value);}
            }
        }
        rows.push(row);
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
        "lrcred" => "https://lrc.red",
        "kugou" => "https://www.kugou.com",
        _ => "https://music.youtube.com",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn per_song_overrides_leave_automatic_order_intact() {
        let config = r#"[{"id":"lrcred","enabled":false},{"id":"youtube"},{"id":"better"}]"#;
        assert_eq!(source_order(config, "lrcred"), ["lrcred"]);
        assert_eq!(source_order(config, ""), ["youtube", "better"]);
        assert!(source_order(config, "other").is_empty());
        assert_eq!(
            source_order("", ""),
            ["better", "unison", "lrclib", "youtube"]
        );
    }

    #[test]
    fn latin_by_key_preserves_words_and_skips_translations() {
        for (lang, text, latin) in [
            ("ja", "空", "sora"),
            ("ko", "하늘", "haneul"),
            ("zh", "天", "tiān"),
        ] {
            let data = parse_ttml(&format!(
                r#"<transliteration xml:lang="en"><text for="a">sky</text></transliteration><transliteration xml:lang="{lang}-Latn"><text for="b">hello</text><text for="a"><span>{latin}</span></text></transliteration><p lrc:key="a" begin="1s"><span begin="1s" end="2s">{text}</span></p><p begin="3s" itunes:key="b">hello</p><p begin="5s">{text}</p>"#
            ));
            let lines = &data["lines"];
            assert_eq!(lines[0]["reading"], latin);
            assert_eq!(lines[0]["words"][0]["text"], text);
            assert!(lines[1]["reading"].is_null() && lines[2]["reading"].is_null());
        }
    }

    #[test]
    fn match_recording_units_and_decode_lrc() {
        use base64::Engine;
        let hits = [
            json!({"artist":"Another","title":"Song","duration":31}),
            json!({"artist":"Band","title":"Song","duration":31.2}),
        ];
        assert_eq!(
            recording(&hits, "song", "band", 31000, false),
            Some(&hits[1])
        );
        let candidates = [json!({"singer":"Band","song":"Song","duration":31000})];
        assert!(recording(&candidates, "Song", "Band", 38000, true).is_none());
        assert!(recording(&candidates, "Song", "Band", 31000, true).is_some());
        let encoded = base64::engine::general_purpose::STANDARD.encode("[00:01.20]歌");
        assert_eq!(decode_kugou(&encoded).unwrap()["lines"][0]["start"], 1200);
        assert!(decode_kugou("???").is_none());
    }

    #[tokio::test]
    #[ignore = "external public lyrics providers"]
    async fn live_sources() {
        let (red, kg) = tokio::join!(
            lrc_red("Hello", "Adele", 295000),
            kugou("Hello", "Adele", 295000)
        );
        for (name, result) in [("lrc.red", red), ("KuGou", kg)] {
            let count = result
                .as_ref()
                .and_then(|v| v["lines"].as_array())
                .map_or(0, Vec::len);
            println!("{name}: {count} lines");
            assert!(count > 0, "{name}");
        }
    }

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
