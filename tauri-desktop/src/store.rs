// JSON dosyasında tutulan anahtar-değer kaydı (Kotlin FileStore).
use crate::util::write_atomic;
use serde_json::{Map, Value};
use std::path::PathBuf;
use std::sync::Mutex;

pub struct FileStore {
    path: PathBuf,
    data: Mutex<Map<String, Value>>,
}

impl FileStore {
    pub fn open(path: PathBuf) -> Self {
        let data = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        FileStore {
            path,
            data: Mutex::new(data),
        }
    }

    pub fn get(&self, key: &str) -> Option<String> {
        let d = self.data.lock().unwrap();
        d.get(key).and_then(|v| v.as_str()).map(|s| s.to_string())
    }

    pub fn put(&self, key: &str, value: Option<&str>) {
        {
            let mut d = self.data.lock().unwrap();
            match value {
                None => {
                    d.remove(key);
                }
                Some(v) => {
                    d.insert(key.to_string(), Value::String(v.to_string()));
                }
            }
        }
        self.save();
    }

    pub fn clear(&self) {
        {
            let mut d = self.data.lock().unwrap();
            d.clear();
        }
        self.save();
    }

    fn save(&self) {
        let snapshot = {
            let d = self.data.lock().unwrap();
            Value::Object(d.clone()).to_string()
        };
        write_atomic(&self.path, snapshot.as_bytes());
    }
}
