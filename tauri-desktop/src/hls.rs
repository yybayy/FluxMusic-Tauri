// HLS akış listesini tek dosyada birleştirir (Kotlin Hls). ffmpeg yoksa kullanılır.
use crate::net;
use std::path::Path;

fn resolve(base: &str, r: &str) -> String {
    url::Url::parse(base)
        .and_then(|u| u.join(r))
        .map(|u| u.to_string())
        .unwrap_or_else(|_| r.to_string())
}

async fn bytes(url: &str) -> Result<Vec<u8>, String> {
    let mut last = String::from("HLS: indirilemedi");
    for attempt in 0..3 {
        let mut req = net::client().get(url).header("User-Agent", net::UA);
        for (k, v) in net::stream_headers() {
            req = req.header(k, v);
        }
        match req.send().await {
            Ok(r) if r.status().is_success() => match r.bytes().await {
                Ok(b) if !b.is_empty() => return Ok(b.to_vec()),
                _ => last = "HLS: boş yanıt".into(),
            },
            Ok(r) => last = format!("HLS: HTTP {}", r.status().as_u16()),
            Err(e) => last = format!("HLS: {e}"),
        }
        if attempt < 2 {
            tokio::time::sleep(std::time::Duration::from_millis(700 * (attempt as u64 + 1))).await;
        }
    }
    Err(last)
}

/// Birleşik dosyayı [out]'a yazar. fMP4 ise true (init + moof parçaları).
pub async fn concat(
    url: &str,
    out: &Path,
    progress: &mut (dyn FnMut(f64) + Send),
) -> Result<bool, String> {
    let list = String::from_utf8_lossy(&bytes(url).await?).to_string();
    if !list.trim_start().starts_with("#EXTM3U") {
        return Err("HLS: akış listesi değil".into());
    }
    let lines: Vec<String> = list
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    for l in &lines {
        if l.starts_with("#EXT-X-KEY") && !l.contains("METHOD=NONE") {
            return Err("HLS: şifreli akış".into());
        }
    }
    if let Some(sub) = lines
        .iter()
        .find(|l| l.starts_with("#EXT-X-STREAM-INF"))
        .and_then(|_| lines.iter().find(|l| !l.starts_with('#')))
    {
        let sub_url = resolve(url, sub);
        return Box::pin(concat(&sub_url, out, progress)).await;
    }
    let init_re = regex_lite::Regex::new(r#"URI="([^"]+)""#).unwrap();
    let init = lines
        .iter()
        .find(|l| l.starts_with("#EXT-X-MAP"))
        .and_then(|l| {
            init_re
                .captures(l)
                .and_then(|c| c.get(1).map(|m| resolve(url, m.as_str())))
        });
    let segs: Vec<String> = lines
        .iter()
        .filter(|l| !l.starts_with('#'))
        .map(|l| resolve(url, l))
        .collect();
    if segs.is_empty() {
        return Err("HLS: parça yok".into());
    }
    use std::io::Write;
    let mut f = std::fs::File::create(out).map_err(|e| e.to_string())?;
    let mut writer = std::io::BufWriter::with_capacity(256 * 1024, &mut f);
    if let Some(i) = &init {
        writer
            .write_all(&bytes(i).await?)
            .map_err(|e| e.to_string())?;
    }
    let n = segs.len();
    for (i, s) in segs.iter().enumerate() {
        writer
            .write_all(&bytes(s).await?)
            .map_err(|e| e.to_string())?;
        progress((i + 1) as f64 / n as f64);
    }
    writer.flush().map_err(|e| e.to_string())?;
    Ok(init.is_some())
}
