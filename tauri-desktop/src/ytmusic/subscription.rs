use super::{first, logged_out, post, text, App};
use serde_json::{json, Value};

pub(super) fn header(response: &Value) -> Option<Value> {
    first(response, "musicImmersiveHeaderRenderer")
        .or_else(|| first(response, "musicVisualHeaderRenderer"))
        .or_else(|| first(response, "musicResponsiveHeaderRenderer"))
}

fn valid_channel(id: &str) -> bool {
    id.len() == 24
        && id.starts_with("UC")
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

// The artist browse ID can differ from the channel that receives subscriptions.
pub(super) fn state(head: &Value, revision: i64) -> Option<Value> {
    let button = head.pointer("/subscriptionButton/subscribeButtonRenderer")?;
    let channel = button.get("channelId")?.as_str()?;
    if !valid_channel(channel) {
        return None;
    }
    Some(json!({
        "channel": channel,
        "subscribed": button.get("subscribed")?.as_bool()?,
        "subs": text(button.get("subscriberCountText")),
        "revision": revision,
    }))
}

const UNKNOWN: &str = "Abonelik doğrulanamadı. Durumu yeniden kontrol et.";
const LOGIN: &str = "YouTube Music hesabını kontrol edip sanatçı sayfasını yeniden aç.";

async fn read(app: &App, artist: &str, revision: i64) -> Result<Value, String> {
    let response = post(app, "browse", json!({"browseId": artist}), "", true)
        .await
        .map_err(|_| UNKNOWN)?;
    if logged_out(&response) || app.account.rev() != revision {
        return Err(LOGIN.into());
    }
    header(&response)
        .and_then(|h| state(&h, revision))
        .ok_or_else(|| UNKNOWN.into())
}

fn change(
    current: &Value,
    channel: &str,
    desired: bool,
) -> Result<Option<(&'static str, Value)>, String> {
    if current["channel"] != channel || !valid_channel(channel) {
        return Err("Sanatçı kanalı değişti. Sayfayı yeniden aç.".into());
    }
    let subscribed = current["subscribed"].as_bool().ok_or(UNKNOWN)?;
    if subscribed == desired {
        return Ok(None);
    }
    let route = if desired {
        "subscription/subscribe"
    } else {
        "subscription/unsubscribe"
    };
    Ok(Some((route, json!({"channelIds": [channel]}))))
}

pub async fn request(app: &App, args: &[Value]) -> Result<Value, String> {
    let artist = args
        .get(1)
        .and_then(Value::as_str)
        .filter(|s| valid_channel(s))
        .ok_or(UNKNOWN)?;
    let revision = args.get(2).and_then(Value::as_i64).ok_or(LOGIN)?;
    if !app.account.logged_in() || app.account.rev() != revision {
        return Err(LOGIN.into());
    }
    let current = read(app, artist, revision).await?;
    if args.len() == 3 {
        return Ok(current);
    }
    let channel = args.get(3).and_then(Value::as_str).ok_or(UNKNOWN)?;
    let desired = args.get(4).and_then(Value::as_bool).ok_or(UNKNOWN)?;
    let Some((route, body)) = change(&current, channel, desired)? else {
        return Ok(current);
    };
    if app.account.rev() != revision {
        return Err(LOGIN.into());
    }
    // A lost response can still mean success. Never repeat the write.
    let _ = post(app, route, body, "", true).await;
    for delay in [0, 800] {
        if app.account.rev() != revision {
            return Err(LOGIN.into());
        }
        if delay > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
        }
        let updated = read(app, artist, revision).await?;
        if change(&updated, channel, desired)?.is_none() {
            return Ok(updated);
        }
    }
    Err(UNKNOWN.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHANNEL: &str = "UC12345678901234567890_-";

    #[test]
    fn honors_button_channel_and_explicit_status() {
        let mut h = json!({"subscriptionButton":{"subscribeButtonRenderer":{
            "channelId": CHANNEL, "subscriberCountText":{"runs":[{"text":"12 B"}]}
        }}});
        assert!(state(&h, 4).is_none());
        h["subscriptionButton"]["subscribeButtonRenderer"]["subscribed"] = json!(false);
        assert_eq!(
            state(&h, 4).unwrap(),
            json!({
                "revision":4, "channel":CHANNEL, "subs":"12 B", "subscribed":false
            })
        );
        assert!(!valid_channel("sc:123"));
        assert!(!valid_channel("UCbad"));
    }

    #[test]
    fn writes_only_for_the_requested_channel_and_only_when_needed() {
        for desired in [true, false] {
            let mut current = json!({"channel": CHANNEL, "subscribed": !desired});
            assert!(change(&current, "UC0000000000000000000000", desired).is_err());
            let (route, body) = change(&current, CHANNEL, desired).unwrap().unwrap();
            assert_eq!(
                route,
                if desired {
                    "subscription/subscribe"
                } else {
                    "subscription/unsubscribe"
                }
            );
            assert_eq!(body, json!({"channelIds":[CHANNEL]}));
            current["subscribed"] = json!(desired);
            assert!(change(&current, CHANNEL, desired).unwrap().is_none());
        }
    }
}
