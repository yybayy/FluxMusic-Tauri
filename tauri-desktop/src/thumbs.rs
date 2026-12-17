// Kapak adresi yardımcıları (Kotlin Yt.kt).
use regex_lite::Regex;
use std::sync::OnceLock;

fn re_fix() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"i\.ytimg\.com/vi(?:_webp)?/([\w-]{11})/(?:hq|sd|)default\.(?:jpg|webp)")
            .unwrap()
    })
}

fn re_scale() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"=w\d+-h\d+[^&]*$").unwrap())
}

pub fn upscale(u: &str) -> String {
    if u.contains("googleusercontent.com") || u.contains("ggpht.com") {
        re_scale().replace(u, "=w1024-h1024-l90-rj").to_string()
    } else {
        fix_thumb(u)
    }
}

pub fn is_square(u: &str) -> bool {
    u.contains("googleusercontent.com") || u.contains("ggpht.com")
}

/// Video küçük resimleri: yüksek çözünürlüklü hq720 (1280×720) kullan.
pub fn fix_thumb(u: &str) -> String {
    match re_fix().captures(u) {
        Some(c) => format!("https://i.ytimg.com/vi/{}/hq720.jpg", &c[1]),
        None => u.to_string(),
    }
}

pub fn video_thumb(id: &str) -> String {
    format!("https://i.ytimg.com/vi/{id}/hq720.jpg")
}

/// Kapak video küçük resmi mi? (i.ytimg.com/vi/.../mqdefault|hqdefault|...)
/// Albüm kapağı googleusercontent/ggpht adreslidir; bu ayrım eski kayıtlara
/// video bayrağı türetmek için kullanılır.
pub fn is_video_thumb(u: &str) -> bool {
    re_fix().is_match(u) || u.contains("i.ytimg.com/vi/")
}

/// Eski ile yeni kapaktan iyisi: kare albüm kapağı video küçük resminden üstün.
pub fn better_thumb(old: &str, new: &str) -> String {
    if new.is_empty() {
        old.to_string()
    } else if old.is_empty() {
        new.to_string()
    } else if is_square(old) && !is_square(new) {
        old.to_string()
    } else {
        new.to_string()
    }
}
