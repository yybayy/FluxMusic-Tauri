use super::{all, card, first, post, search_row, text, App};
use serde_json::{json, Value};

fn suggestions(response: &Value) -> Vec<String> {
    let mut rows = Vec::new();
    for row in all(response, "searchSuggestionRenderer") {
        let title = text(row.get("suggestion"));
        if !title.trim().is_empty() && !rows.contains(&title) {
            rows.push(title);
            if rows.len() == 6 {
                break;
            }
        }
    }
    rows
}

pub async fn suggest(app: &App, query: &str) -> Result<Value, String> {
    let response = post(
        app,
        "music/get_search_suggestions",
        json!({"input":query}),
        "",
        false,
    )
    .await?;
    Ok(json!(suggestions(&response)))
}

pub(super) fn correction(response: &Value) -> Option<String> {
    for key in ["didYouMeanRenderer", "showingResultsForRenderer"] {
        if let Some(row) = first(response, key) {
            let title = text(
                row.get("correctedQuery")
                    .or_else(|| row.get("correctedQueryText")),
            );
            if !title.trim().is_empty() {
                return Some(title);
            }
            if let Some(query) = row
                .pointer("/correctedQueryEndpoint/searchEndpoint/query")
                .and_then(Value::as_str)
            {
                return Some(query.to_owned());
            }
        }
    }
    None
}

fn item(node: &Value) -> Option<Value> {
    if let Some(row) = node.get("musicTwoRowItemRenderer") {
        return card(row, true);
    }
    if let Some(row) = node.get("musicResponsiveListItemRenderer") {
        return search_row(row);
    }
    let button = node.get("musicNavigationButtonRenderer")?;
    let title = text(button.get("buttonText"));
    let params = button
        .pointer("/clickCommand/browseEndpoint/params")?
        .as_str()?;
    if title.is_empty() || params.is_empty() {
        return None;
    }
    Some(json!({"kind":"mood","title":title,"params":params}))
}

fn sections(response: &Value) -> Value {
    let mut result = Vec::new();
    let root = first(response, "sectionListRenderer");
    let blocks = root.as_ref().and_then(|v| v["contents"].as_array());
    // Some album pages return a single grid directly under the selected tab.
    let fallback;
    let blocks = match blocks {
        Some(blocks) => blocks.as_slice(),
        None => {
            fallback = [json!({"gridRenderer":first(response, "gridRenderer")})];
            &fallback
        }
    };
    for block in blocks {
        let Some(shelf) = [
            "musicCarouselShelfRenderer",
            "gridRenderer",
            "musicShelfRenderer",
        ]
        .iter()
        .find_map(|key| block.get(*key)) else {
            continue;
        };
        let heading = first(&shelf["header"], "title");
        let title = text(heading.as_ref().or_else(|| shelf.get("title")));
        let items: Vec<_> = shelf
            .get("items")
            .or_else(|| shelf.get("contents"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(item)
            .collect();
        if !items.is_empty() {
            result.push(json!({"title":title,"items":items}));
        }
    }
    Value::Array(result)
}

pub async fn explore(app: &App, page: &str, params: &str) -> Result<Value, String> {
    let id = match page {
        "charts" => "FEmusic_charts",
        "moods" => "FEmusic_moods_and_genres",
        "category" if !params.is_empty() => "FEmusic_moods_and_genres_category",
        "new" => "FEmusic_new_releases_albums",
        _ => return Err("Bilinmeyen Keşfet sayfası".into()),
    };
    let mut body = json!({"browseId":id});
    if page == "category" {
        body["params"] = json!(params);
    }
    Ok(sections(&post(app, "browse", body, "", false).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_runs_and_corrections() {
        let row = json!({"searchSuggestionRenderer":{"suggestion":{"runs":[{"text":"ab"},{"text":" cd"}]}}});
        assert_eq!(suggestions(&json!([row, row])), ["ab cd"]);
        assert_eq!(
            correction(
                &json!({"didYouMeanRenderer":{"correctedQuery":{"runs":[{"text":"müzik"}]}}})
            )
            .as_deref(),
            Some("müzik")
        );
        assert_eq!(correction(&json!({"showingResultsForRenderer":{"correctedQueryEndpoint":{"searchEndpoint":{"query":"pop"}}}})).as_deref(),Some("pop"));
    }

    #[test]
    fn browse_cards_keep_navigation_and_order() {
        let album = json!({"musicTwoRowItemRenderer":{"title":{"simpleText":"A"},"navigationEndpoint":{"browseEndpoint":{"browseId":"MPRE1"}}}});
        let mood = json!({"musicNavigationButtonRenderer":{"buttonText":{"simpleText":"Rock"},"clickCommand":{"browseEndpoint":{"params":"abc"}}}});
        let grid = json!({"gridRenderer":{"items":[album]}});
        assert_eq!(sections(&grid)[0]["items"][0]["list"], "MPRE1");
        let result = sections(
            &json!({"sectionListRenderer":{"contents":[{"musicCarouselShelfRenderer":{"header":{"musicCarouselShelfBasicHeaderRenderer":{"title":{"simpleText":"Türler"}}},"contents":[{},mood]}},grid]}}),
        );
        assert_eq!(result[0]["title"], "Türler");
        assert_eq!(result[0]["items"][0]["params"], "abc");
        assert_eq!(result[1]["items"][0]["kind"], "album");
    }
}
