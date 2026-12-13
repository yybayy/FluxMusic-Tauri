// Ortak yardımcılar: JSON erişimi, dosya taşıma, zaman.
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn opt_str(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

pub fn opt_str_d(v: &Value, k: &str, d: &str) -> String {
    v.get(k)
        .and_then(|x| x.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| d.to_string())
}

pub fn opt_i64(v: &Value, k: &str, d: i64) -> i64 {
    v.get(k).and_then(|x| x.as_i64()).unwrap_or(d)
}

pub fn opt_i32(v: &Value, k: &str, d: i32) -> i32 {
    v.get(k)
        .and_then(|x| x.as_i64())
        .map(|n| n as i32)
        .unwrap_or(d)
}

pub fn opt_bool(v: &Value, k: &str, d: bool) -> bool {
    match v.get(k) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s == "true",
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        _ => d,
    }
}

/// Argüman dizisinden (JSON dizi) konumla metin.
pub fn astr(a: &[Value], i: usize) -> String {
    a.get(i).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

pub fn aint(a: &[Value], i: usize) -> i32 {
    a.get(i).and_then(|x| x.as_i64()).unwrap_or(0) as i32
}

pub fn along(a: &[Value], i: usize) -> i64 {
    a.get(i).and_then(|x| x.as_i64()).unwrap_or(0)
}

pub fn abool(a: &[Value], i: usize) -> bool {
    a.get(i).and_then(|x| x.as_bool()).unwrap_or(false)
}

pub fn af64(a: &[Value], i: usize) -> f64 {
    a.get(i).and_then(|x| x.as_f64()).unwrap_or(0.0)
}

/// Geçici dosyayı hedefin yerine koy (Windows'ta rename var olanın üstüne yazamaz).
pub fn move_over(tmp: &Path, dest: &Path) -> bool {
    if fs::rename(tmp, dest).is_ok() {
        return true;
    }
    #[cfg(windows)]
    {
        let _ = fs::remove_file(dest);
        return fs::rename(tmp, dest).is_ok();
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Yaz: önce `.tmp`, sonra yerine koy.
pub fn write_atomic(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = path.with_file_name(format!(
        "{}.tmp",
        path.file_name().and_then(|s| s.to_str()).unwrap_or("f")
    ));
    if fs::write(&tmp, bytes).is_ok() {
        if !move_over(&tmp, path) {
            let _ = fs::remove_file(&tmp);
        }
    }
}

/// Kotlin `String.hashCode()` eşdeğeri (Java, signed 32-bit).
pub fn java_hash(s: &str) -> i32 {
    let mut h: i32 = 0;
    for c in s.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(c as i32);
    }
    h
}

/// Windows'ta alt süreçlerin konsol (cmd) penceresi açmasını engelleyen bayrak.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// `std::process::Command` alt süreci için konsol penceresini gizle (Windows).
pub fn hide_console(cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// `tokio::process::Command` alt süreci için konsol penceresini gizle (Windows).
pub fn hide_console_tokio(cmd: &mut tokio::process::Command) {
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// Data URL / blob / about gibi özel şemalar.
pub fn is_special_uri(uri: &str) -> bool {
    uri.starts_with("about:") || uri.starts_with("data:") || uri.starts_with("blob:")
}
