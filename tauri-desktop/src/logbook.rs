// AYAR → OLAYLAR panelinde görünen kısa kayıt (son 200 satır).
use crate::util::now_ms;
use std::collections::VecDeque;
use std::sync::Mutex;

#[derive(Clone)]
pub struct Line {
    pub id: i64,
    pub time: i64,
    pub tag: String,
    pub text: String,
}

pub struct Logbook {
    lines: Mutex<VecDeque<Line>>,
    next: Mutex<i64>,
}

impl Logbook {
    pub fn new() -> Self {
        Logbook {
            lines: Mutex::new(VecDeque::new()),
            next: Mutex::new(1),
        }
    }

    pub fn add(&self, tag: &str, text: &str) {
        eprintln!("{tag} {text}");
        let id = {
            let mut n = self.next.lock().unwrap();
            let id = *n;
            *n += 1;
            id
        };
        let mut l = self.lines.lock().unwrap();
        l.push_back(Line {
            id,
            time: now_ms(),
            tag: tag.to_string(),
            text: text.to_string(),
        });
        while l.len() > 200 {
            l.pop_front();
        }
    }

    pub fn since(&self, id: i64) -> Vec<Line> {
        let l = self.lines.lock().unwrap();
        l.iter().filter(|x| x.id > id).cloned().collect()
    }

    pub fn clear(&self) {
        self.lines.lock().unwrap().clear();
    }
}

impl Default for Logbook {
    fn default() -> Self {
        Self::new()
    }
}
