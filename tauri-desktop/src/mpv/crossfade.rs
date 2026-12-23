use super::*;
use tokio::sync::mpsc::error::TryRecvError;

// A standby engine has no queue, timers, history or supervisor of its own.
// Dropping a pending load (including cancellation during launch) reaps it.
struct Standby(Box<MpvPlayer>);
impl Drop for Standby {
    fn drop(&mut self) {
        self.0.reap_engine();
        if !cfg!(windows) {
            let _ = std::fs::remove_file(&self.0.ipc_path);
        }
    }
}

pub(super) struct Fade {
    id: String,
    task: tokio::task::AbortHandle,
    deck: Option<Deck>,
}

impl Drop for Fade {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct Deck {
    engine: Standby,
    events: Events,
    expires: Option<u64>,
    entry: Option<i64>,
    duration: i64,
    position: i64,
    started_at: Option<i64>,
    fraction: f64,
    ready: bool,
    buffering: bool,
}

impl Deck {
    fn update(&mut self) -> bool {
        loop {
            let event = match self.events.try_recv() {
                Ok(e) => e,
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => return false,
            };
            match event["event"].as_str() {
                Some("end-file" | "shutdown") => return false,
                Some("playback-restart") => self.ready = true,
                Some("property-change") => {
                    let value = &event["data"];
                    let ms = (value.as_f64().unwrap_or_default() * 1000.) as i64;
                    match event["name"].as_str() {
                        Some("time-pos") => self.position = ms,
                        Some("duration") => self.duration = ms,
                        Some("paused-for-cache") => self.buffering = value == true,
                        _ => {}
                    }
                }
                None if event["request_id"] == 1 => {
                    self.entry = event["data"]["playlist_entry_id"].as_i64();
                    if self.entry.is_none() {
                        return false;
                    }
                }
                _ => {}
            }
        }
    }
}

impl Inner {
    pub(super) fn resume_deck(&self) {
        if self
            .fade
            .as_ref()
            .and_then(|f| f.deck.as_ref())
            .is_some_and(|d| d.started_at.is_some())
        {
            self.deck_command(json!(["set_property", "pause", false]));
        }
    }

    pub(super) fn deck_command(&self, cmd: Value) {
        if let Some(deck) = self.fade.as_ref().and_then(|f| f.deck.as_ref()) {
            deck.engine.0.send_cmd(cmd);
        }
    }

    pub(super) fn successor_changed(&self) -> bool {
        self.fade
            .as_ref()
            .is_some_and(|f| self.upcoming().map(|i| &self.items[i]) != Some(&f.id))
    }
}

// mpv software volume uses a cubic amplitude curve. Keep the sum of
// the two linear gains constant, including when the user changes volume.
fn levels(base: i32, fraction: f64) -> (f64, f64) {
    (
        base as f64 * (1. - fraction).cbrt(),
        base as f64 * fraction.cbrt(),
    )
}

impl MpvPlayer {
    pub(super) fn mix_volume(&self, g: &Inner) {
        let fraction = g
            .fade
            .as_ref()
            .and_then(|f| f.deck.as_ref())
            .map_or(0., |d| d.fraction);
        let (a, b) = levels(g.volume, fraction);
        self.send_cmd(json!(["set_property", "volume", a]));
        g.deck_command(json!(["set_property", "volume", b]));
    }

    pub(super) fn cancel_mix(&self, g: &mut Inner) {
        if g.fade.take().is_some() {
            self.mix_volume(g);
        }
    }

    async fn prepare_deck(&self, id: &str, serial: u64) -> Option<Deck> {
        let stream = self.resolve(id).await.ok()?;
        if stream.video || stream.audio.is_some() {
            return None;
        }
        let path = format!("{}-mix-{serial}", self.ipc_path);
        let engine = Standby(Box::new(Self::new(self.app.clone(), path)));
        let p = &engine.0;
        let conn = p.open_engine().await.ok()?;
        let events = p.events(conn);
        p.send_cmd(json!(["set_property", "pause", true]));
        p.send_cmd(json!(["set_property", "volume", 0]));
        p.observe_transport();
        p.configure_audio();
        p.send_ipc(json!({"command":["loadfile",stream.url,"replace"], "request_id":1}));
        Some(Deck {
            engine,
            events,
            expires: crate::ytmusic::stream_expiry(&stream.url),
            entry: None,
            duration: 0,
            position: 0,
            started_at: None,
            fraction: 0.,
            ready: false,
            buffering: false,
        })
    }

    // Driven by playback time, never by wall time. A slow or broken load
    // leaves the original at full volume and falls back to normal EOF.
    pub(super) fn tick_mix(self: &Arc<Self>, g: &mut Inner) {
        let window = self.mix_ms.load(Ordering::Relaxed);
        let duration = self.duration_ms();
        let left = duration - self.position_ms();
        if window == 0
            || g.successor_changed()
            || g.ab_b >= 0
            || g.video_active
            || duration <= window + 1000
            || left > window + 2000
        {
            self.cancel_mix(g);
            return;
        }
        if !g.want || g.entry.is_none() || self.paused.load(Ordering::SeqCst) || g.buffering {
            return;
        }
        if g.fade.is_none() && !g.mix_attempted && left > 500 {
            let Some(i) = g.upcoming() else { return };
            let id = g.items[i].clone();
            let next = id.clone();
            let me = self.clone();
            g.mix_attempted = true;
            g.mix_serial += 1;
            let serial = g.mix_serial;
            let task = tokio::spawn(async move {
                let deck = me.prepare_deck(&next, serial).await;
                let mut g = me.inner.lock().unwrap();
                if g.mix_serial == serial {
                    if let Some(f) = &mut g.fade {
                        f.deck = deck;
                    }
                }
            });
            g.fade = Some(Fade {
                id,
                task: task.abort_handle(),
                deck: None,
            });
        }
        let Some(d) = g.fade.as_mut().and_then(|f| f.deck.as_mut()) else {
            return;
        };
        if !d.update() || (d.buffering && d.started_at.is_some()) {
            self.cancel_mix(g);
            return;
        }
        if !d.ready || d.buffering || d.entry.is_none() || left > window {
            return;
        }
        if d.started_at.is_none() {
            if left < 250 || d.duration <= left + 500 {
                return;
            }
            d.started_at = Some(left);
            d.engine
                .0
                .send_cmd(json!(["set_property", "speed", g.speed]));
            d.engine.0.send_cmd(json!(["set_property", "pause", false]));
        }
        let span = d.started_at.unwrap();
        // A decoder may stall without emitting paused-for-cache.
        if span - left - d.position > 750 {
            self.cancel_mix(g);
            return;
        }
        if d.position > 0 {
            d.fraction = (1. - left as f64 / span as f64).clamp(0., 1.);
            self.mix_volume(g);
        }
    }

    pub(super) fn promote(self: &Arc<Self>, token: i64) -> bool {
        let mut g = self.inner.lock().unwrap();
        if g.load_token != token {
            return true;
        }
        if g.fade.is_none() {
            return false;
        }
        if g.successor_changed() {
            self.cancel_mix(&mut g);
            return false;
        }
        let Some(index) = g.upcoming() else {
            return false;
        };
        let Some(mut d) = g.fade.as_mut().and_then(|f| f.deck.take()) else {
            return false;
        };
        if !d.update()
            || d.started_at.is_none()
            || d.position <= 0
            || d.buffering
            || d.started_at.is_some_and(|span| span - d.position > 750)
        {
            self.cancel_mix(&mut g);
            return false;
        }
        let next = &d.engine.0;
        let pid = next.mpv_pid.load(Ordering::SeqCst);
        self.reap_engine();
        *self.proc.lock().unwrap() = next.proc.lock().unwrap().take();
        *self.tx.lock().unwrap() = next.tx.lock().unwrap().take();
        self.mpv_pid.store(pid, Ordering::SeqCst);
        write_atomic(&self.pid_file, format!("{pid} 0").as_bytes());
        g.handoff = Some(d.events);
        let previous = g.items[g.index as usize].clone();
        let id = g.items[index].clone();
        g.advance_load();
        g.index = index as i64;
        g.next_adds = 0;
        g.ab_a = -1;
        g.ab_b = -1;
        g.errors_in_row = 0;
        g.retried = false;
        g.issue = None;
        g.http_error = None;
        g.entry = d.entry;
        g.expires = d.expires;
        g.started = true;
        g.state = 3;
        self.pos_ms.store(d.position, Ordering::SeqCst);
        self.dur_ms.store(d.duration, Ordering::SeqCst);
        self.mix_volume(&g);
        self.send_cmd(json!(["set_property", "pause", !g.want]));
        self.observe_audio(&mut g);
        drop(g);
        self.app.history.flush_open();
        if let Some(song) = self.app.library.get(&previous) {
            self.app.taste.record_finish(&previous, &song.artist);
        }
        if let Some(song) = self.app.library.get(&id) {
            self.app.taste.record_start(&song);
        }
        self.app.library.mark_played_nowrite(&id);
        self.report_yt_history();
        self.sync_preload_now();
        self.kick_suggestions();
        self.save();
        true
    }
}

#[test]
fn mix_preserves_linear_gain_and_mute() {
    for base in [0, 40, 100, 130] {
        for step in 0..=100 {
            let (a, b) = levels(base, step as f64 / 100.);
            assert!((a.powi(3) + b.powi(3) - (base as f64).powi(3)).abs() < 0.000001);
        }
    }
}
