// Windows DPAPI user-scoped storage (Kotlin DesktopSecureStore).
// Dosya yalnızca DPAPI şifreli metin tutar. Windows dışında crypt() hata döner; çağıranlar zaten yalnızca Windows'ta SecureStore açar.
use crate::util::write_atomic;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
#[cfg(windows)]
use std::io::Write;
#[cfg(windows)]
use std::process::{Command, Stdio};

pub struct SecureStore {
    path: PathBuf,
    values: Mutex<Map<String, Value>>,
    decrypted: Mutex<HashMap<String, String>>,
    unreadable: Mutex<HashSet<String>>,
}

impl SecureStore {
    pub fn open(path: PathBuf) -> Self {
        let values = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        SecureStore {
            path,
            values: Mutex::new(values),
            decrypted: Mutex::new(HashMap::new()),
            unreadable: Mutex::new(HashSet::new()),
        }
    }

    pub fn get(&self, key: &str) -> Option<String> {
        let protected = {
            let v = self.values.lock().unwrap();
            v.get(key)
                .and_then(|x| x.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
        }?;
        if self.unreadable.lock().unwrap().contains(key) {
            return None;
        }
        if let Some(d) = self.decrypted.lock().unwrap().get(key) {
            return Some(d.clone());
        }
        match crypt(&protected, false) {
            Ok(plain) => {
                self.decrypted
                    .lock()
                    .unwrap()
                    .insert(key.to_string(), plain.clone());
                Some(plain)
            }
            Err(_) => {
                self.unreadable.lock().unwrap().insert(key.to_string());
                None
            }
        }
    }

    pub fn put(&self, key: &str, value: Option<&str>) {
        match value {
            None => {
                self.values.lock().unwrap().remove(key);
                self.decrypted.lock().unwrap().remove(key);
                self.unreadable.lock().unwrap().remove(key);
            }
            Some(v) => match crypt(v, true) {
                Ok(protected) => {
                    self.values
                        .lock()
                        .unwrap()
                        .insert(key.to_string(), Value::String(protected));
                    self.decrypted
                        .lock()
                        .unwrap()
                        .insert(key.to_string(), v.to_string());
                    self.unreadable.lock().unwrap().remove(key);
                }
                Err(_) => return,
            },
        }
        self.save();
    }

    pub fn clear(&self) {
        self.values.lock().unwrap().clear();
        self.decrypted.lock().unwrap().clear();
        self.unreadable.lock().unwrap().clear();
        self.save();
    }

    fn save(&self) {
        let snapshot = {
            let v = self.values.lock().unwrap();
            Value::Object(v.clone()).to_string()
        };
        write_atomic(&self.path, snapshot.as_bytes());
    }
}

fn crypt(input: &str, encrypt: bool) -> Result<String, String> {
    #[cfg(windows)]
    {
        crypt_windows(input, encrypt)
    }
    #[cfg(not(windows))]
    {
        let _ = (input, encrypt);
        Err("secure store yalnızca Windows'ta kullanılabilir".into())
    }
}

#[cfg(windows)]
fn crypt_windows(input: &str, encrypt: bool) -> Result<String, String> {
    let script = if encrypt {
        "$ErrorActionPreference='Stop'; $s=ConvertTo-SecureString ([Console]::In.ReadToEnd()) -AsPlainText -Force; ConvertFrom-SecureString $s"
    } else {
        "$ErrorActionPreference='Stop'; $s=ConvertTo-SecureString ([Console]::In.ReadToEnd()); $p=[Runtime.InteropServices.Marshal]::SecureStringToBSTR($s); try { [Runtime.InteropServices.Marshal]::PtrToStringBSTR($p) } finally { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($p) }"
    };
    let mut c = Command::new("powershell.exe");
    c.args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        script,
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    crate::util::hide_console(&mut c);
    let mut child = c.spawn().map_err(|e| e.to_string())?;
    if let Some(mut si) = child.stdin.take() {
        let _ = si.write_all(input.as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err("Windows güvenli kasası kullanılamadı".into());
    }
    let s = String::from_utf8_lossy(&out.stdout)
        .trim_end_matches(['\r', '\n'])
        .to_string();
    Ok(s)
}
