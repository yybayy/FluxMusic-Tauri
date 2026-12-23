//! Account-only data. Never use the shared local history or Song.liked as an account cache.
use super::*;

fn browse_id(kind: &str) -> Result<&'static str, String> {
    match kind {
        "ytHistory" => Ok("FEmusic_history"),
        "artists" => Ok("FEmusic_library_corpus_artists"),
        "albums" => Ok("FEmusic_liked_albums"),
        "likes" => Ok("VLLM"),
        _ => Err("Geçersiz kitaplık bölümü".into()),
    }
}

pub(super) fn artist_ids(row: &Value) -> Value {
    // Only the byline belongs to this track. Menu links may point at unrelated artists.
    let mut ids = Vec::new();
    for col in row["flexColumns"].as_array().into_iter().flatten().skip(1) {
        for ep in all(col, "browseEndpoint") {
            if let Some(id) = ep["browseId"].as_str().filter(|id| id.starts_with("UC")) {
                if !ids.iter().any(|known| known == id) {
                    ids.push(id.to_owned());
                }
            }
        }
    }
    json!(ids)
}

fn entry(kind: &str, row: &Value, date: &str) -> Option<Value> {
    let cols = row.get("flexColumns").and_then(Value::as_array);
    if matches!(kind, "likes" | "ytHistory") {
        let mut song = song_of(row)?.ui_json();
        if kind == "likes" {
            song["artistIds"] = artist_ids(row);
        } else {
            song["date"] = json!(date);
        }
        return Some(song);
    }
    let id = row.pointer("/navigationEndpoint/browseEndpoint/browseId")
        .or_else(|| row.pointer("/flexColumns/0/musicResponsiveListItemFlexColumnRenderer/text/runs/0/navigationEndpoint/browseEndpoint/browseId"))?.as_str()?;
    if !id.starts_with(if kind == "artists" { "UC" } else { "MPRE" }) {
        return None;
    }
    let (title, sub) = if cols.is_some() {
        let parts = flex_texts(row);
        (
            parts.first()?.clone(),
            parts.get(1).cloned().unwrap_or_default(),
        )
    } else {
        (text(row.get("title")), text(row.get("subtitle")))
    };
    let thumb = last_thumb(
        row.get("thumbnailRenderer")
            .or_else(|| row.get("thumbnail")),
    );
    Some(json!({"id":id,"title":title,"sub":sub,"thumb":thumb}))
}

#[derive(Default)]
struct Page {
    items: Vec<Value>,
    next: Option<String>,
    date: String,
    found: bool,
}
impl Page {
    fn walk(&mut self, kind: &str, node: &Value) {
        match node {
            Value::Array(list) => {
                for child in list {
                    self.walk(kind, child);
                }
            }
            Value::Object(obj) => {
                for (key, child) in obj {
                    match key.as_str() {
                        "musicShelfRenderer"
                        | "musicPlaylistShelfRenderer"
                        | "musicShelfContinuation"
                        | "musicPlaylistShelfContinuation"
                        | "gridRenderer"
                        | "gridContinuation"
                        | "sectionListContinuation"
                        | "appendContinuationItemsAction" => {
                            self.found = true;
                            let title = text(child.get("title"));
                            if !title.is_empty() {
                                self.date = title;
                            }
                            for key in ["contents", "items", "continuationItems", "continuations"] {
                                if let Some(list) = child.get(key) {
                                    self.walk(kind, list);
                                }
                            }
                        }
                        "musicResponsiveListItemRenderer" | "musicTwoRowItemRenderer" => {
                            if let Some(item) = entry(kind, child, &self.date) {
                                self.items.push(item);
                            }
                        }
                        "nextContinuationData" | "continuationCommand" => {
                            if let Some(token) = child["token"]
                                .as_str()
                                .or_else(|| child["continuation"].as_str())
                                .filter(|t| !t.is_empty())
                            {
                                self.next = Some(token.into());
                            }
                        }
                        "messageRenderer" | "musicNoContentRenderer" => self.found = true,
                        "header" | "menu" | "background" | "trackingParams" | "responseContext" => {
                            ()
                        }
                        _ => self.walk(kind, child),
                    }
                }
            }
            _ => (),
        }
    }
}

fn parse(kind: &str, response: &Value) -> Result<Value, String> {
    let mut page = Page::default();
    if kind == "likes" {
        // Exclude suggestions below the playlist.
        if let Some(shelf) = first(response, "musicPlaylistShelfRenderer") {
            page.walk(kind, &json!({"musicPlaylistShelfRenderer":shelf}));
        } else {
            page.walk(kind, response);
        }
    } else {
        page.walk(kind, response);
    }
    if !page.found && page.items.is_empty() {
        return Err("Kitaplık yanıtı okunamadı".into());
    }
    Ok(json!({"items":page.items,"next":page.next}))
}

fn rating(id: &str, on: bool) -> Result<(&'static str, Value), String> {
    let video = id
        .strip_prefix("yt:")
        .filter(|s| {
            s.len() == 11
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
        })
        .ok_or("Geçersiz video")?;
    Ok((
        if on { "like/like" } else { "like/removelike" },
        json!({"target":{"videoId":video}}),
    ))
}

pub async fn request(app: &App, name: &str, args: &[Value]) -> Result<Value, String> {
    let rev = args.get(1).and_then(Value::as_i64).ok_or("Hesap gerekli")?;
    let check = || {
        if app.account.rev() == rev && app.account.logged_in() {
            Ok(())
        } else {
            Err("YouTube hesabı değişti")
        }
    };
    check()?;
    let key = args.get(2).and_then(Value::as_str).ok_or("Eksik istek")?;
    let mut query = String::new();
    let write = name == "ytRate";
    let (endpoint, body) = if write {
        rating(
            key,
            args.get(3).and_then(Value::as_bool).ok_or("Eksik beğeni")?,
        )?
    } else {
        let id = browse_id(key)?;
        let body = match args
            .get(3)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            None => json!({"browseId":id}),
            Some(token) => {
                let t = percent_encoding::utf8_percent_encode(
                    token,
                    percent_encoding::NON_ALPHANUMERIC,
                );
                query = format!("&ctoken={t}&continuation={t}&type=next");
                json!({"continuation":token})
            }
        };
        ("browse", body)
    };
    let cfg = current_config(app).await;
    let cookie = app.account.cookie.lock().unwrap().clone();
    check()?;
    let response = post_raw(app, endpoint, &body, &query, &cookie, &cfg, true).await?;
    check()?;
    if logged_out(&response) || response.get("error").is_some() {
        return Err("YouTube Music hesabını kontrol et".into());
    }
    if write {
        if response.get("responseContext").is_none() {
            return Err("Beğeni doğrulanamadı".into());
        }
        return Ok(json!({"ok":true}));
    }
    parse(key, &response)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row() -> Value {
        json!({"musicResponsiveListItemRenderer":{
            "playlistItemData":{"videoId":"abcdefghijk"},
            "flexColumns":[
                {"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Track"}]}}},
                {"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[
                    {"text":"A","navigationEndpoint":{"browseEndpoint":{"browseId":"UC1"}}},
                    {"text":"B","navigationEndpoint":{"browseEndpoint":{"browseId":"UC2"}}},
                    {"text":"Album","navigationEndpoint":{"browseEndpoint":{"browseId":"MPRE1"}}}
                ]}}}
            ],"menu":{"browseEndpoint":{"browseId":"UC3"}}
        }})
    }
    #[test]
    fn history_keeps_dates_and_repeated_plays() {
        let data = json!({"contents":[
            {"musicShelfRenderer":{"title":{"runs":[{"text":"Bugün"}]},"contents":[row(),row()]}},
            {"musicShelfRenderer":{"title":{"runs":[{"text":"Dün"}]},"contents":[row()]}}
        ],"continuations":[{"nextContinuationData":{"continuation":"next"}}]});
        let page = parse("ytHistory", &data).unwrap();
        assert_eq!(page["items"][0]["date"], "Bugün");
        assert_eq!(page["items"][1]["date"], "Bugün");
        assert_eq!(page["items"][2]["date"], "Dün");
        assert_eq!(page["next"], "next");
    }
    #[test]
    fn likes_use_artist_links_and_exclude_suggestions() {
        let data = json!({"musicPlaylistShelfRenderer":{"contents":[row(),{"continuationItemRenderer":{"continuationEndpoint":{"continuationCommand":{"token":"page2"}}}}]},"musicShelfRenderer":{"contents":[row()]}});
        let page = parse("likes", &data).unwrap();
        assert_eq!(page["items"].as_array().unwrap().len(), 1);
        assert_eq!(page["items"][0]["artistIds"], json!(["UC1", "UC2"]));
        assert_eq!(page["next"], "page2");
    }
    #[test]
    fn albums_and_subscriptions_use_different_endpoints_and_layouts() {
        assert_eq!(
            browse_id("artists").unwrap(),
            "FEmusic_library_corpus_artists"
        );
        let mut artist = row();
        artist["musicResponsiveListItemRenderer"]["navigationEndpoint"] =
            json!({"browseEndpoint":{"browseId":"UC123"}});
        let data = json!({"musicShelfContinuation":{"contents":[artist]}});
        assert_eq!(parse("artists", &data).unwrap()["items"][0]["id"], "UC123");
        let data = json!({"gridContinuation":{"items":[{"musicTwoRowItemRenderer":{"navigationEndpoint":{"browseEndpoint":{"browseId":"MPRE1"}},"title":{"runs":[{"text":"Album"}]}}}]}});
        assert_eq!(
            parse("albums", &data).unwrap()["items"][0]["title"],
            "Album"
        );
        assert!(parse("albums", &json!({})).is_err());
        assert!(browse_id("clearHistory").is_err());
    }
    #[test]
    fn rate_only_targets_video() {
        assert!(rating("sc:abcdefghijk", true).is_err());
        assert_eq!(
            rating("yt:abcdefghijk", false).unwrap(),
            (
                "like/removelike",
                json!({"target":{"videoId":"abcdefghijk"}})
            )
        );
    }
}
