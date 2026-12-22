use crate::privacy::PrivacyFilter;
use parking_lot::Mutex;
use rdev::{EventType, Key};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use typr_analytics::{Inferrer, MARKER_EVENT, WORD_DELETE_KEY};
use typr_db::{queries, Database, KeyEvent};

const FLUSH_INTERVAL: Duration = Duration::from_secs(3);
const BATCH_SIZE: usize = 500;

#[derive(Debug, Clone, Default)]
pub struct CaptureState {
    pub running: bool,
    pub paused: bool,
    pub events_buffered: usize,
    pub session_id: Option<String>,
}

pub struct CaptureConfig {
    pub db_path: std::path::PathBuf,
    pub session_id: String,
}

pub struct CaptureHandle {
    stop: Arc<AtomicBool>,
    listen_thread: Option<JoinHandle<()>>,
    flush_thread: Option<JoinHandle<()>>,
    buffer: Arc<Mutex<Vec<KeyEvent>>>,
    state: Arc<Mutex<CaptureState>>,
    privacy: Arc<Mutex<PrivacyFilter>>,
    /// Passive-inference state carried across flush batches.
    inferrer: Arc<Mutex<Inferrer>>,
    /// Origin of `ts_monotonic` for every event in this session.
    started: Instant,
    db_path: std::path::PathBuf,
    session_id: String,
}

impl CaptureHandle {
    pub fn start(config: CaptureConfig, blocklist: Vec<String>) -> Result<Self, String> {
        let db = Database::open(&config.db_path).map_err(|e| e.to_string())?;
        queries::create_session(db.conn(), &config.session_id, "passive")
            .map_err(|e| e.to_string())?;
        let salt = queries::get_or_create_title_hash_salt(db.conn()).map_err(|e| e.to_string())?;

        let stop = Arc::new(AtomicBool::new(false));
        let buffer = Arc::new(Mutex::new(Vec::with_capacity(BATCH_SIZE)));
        let state = Arc::new(Mutex::new(CaptureState {
            running: true,
            paused: false,
            events_buffered: 0,
            session_id: Some(config.session_id.clone()),
        }));
        let privacy = Arc::new(Mutex::new(PrivacyFilter::new(blocklist, salt)));
        let inferrer = Arc::new(Mutex::new(Inferrer::new()));
        // Anchor timestamps to capture start so deltas between keystrokes are
        // meaningful (the old `Instant::now().elapsed()` was always ~0).
        let started = Instant::now();

        let stop_listen = stop.clone();
        let buffer_listen = buffer.clone();
        let state_listen = state.clone();
        let privacy_listen = privacy.clone();
        let session_id_listen = config.session_id.clone();
        let db_path_listen = config.db_path.clone();

        let listen_thread = thread::spawn(move || {
            let _ = run_listen(
                stop_listen,
                buffer_listen,
                state_listen,
                privacy_listen,
                session_id_listen,
                db_path_listen,
                started,
            );
        });

        let stop_flush = stop.clone();
        let buffer_flush = buffer.clone();
        let state_flush = state.clone();
        let inferrer_flush = inferrer.clone();
        let session_id_flush = config.session_id.clone();
        let db_path_flush = config.db_path.clone();

        let flush_thread = thread::spawn(move || {
            while !stop_flush.load(Ordering::SeqCst) {
                thread::sleep(FLUSH_INTERVAL);
                flush_buffer(&db_path_flush, &buffer_flush, &state_flush, &inferrer_flush, &session_id_flush, false);
            }
            flush_buffer(&db_path_flush, &buffer_flush, &state_flush, &inferrer_flush, &session_id_flush, false);
        });

        Ok(Self {
            stop,
            listen_thread: Some(listen_thread),
            flush_thread: Some(flush_thread),
            buffer,
            state,
            privacy,
            inferrer,
            started,
            db_path: config.db_path,
            session_id: config.session_id,
        })
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.flush_thread.take() {
            let _ = t.join();
        }
        // Last batch, then commit the word still being typed.
        flush_buffer(&self.db_path, &self.buffer, &self.state, &self.inferrer, &self.session_id, true);
        if let Ok(db) = Database::open(&self.db_path) {
            let _ = queries::end_session(db.conn(), &self.session_id);
        }
        // listen thread may block until app exit; drop the handle to detach it for v1
        if let Some(t) = self.listen_thread.take() {
            drop(t);
        }
        self.state.lock().running = false;
    }

    pub fn set_paused(&self, paused: bool) {
        self.privacy.lock().set_paused(paused);
        self.state.lock().paused = paused;
        // Keys typed while paused are never seen, so don't let inference
        // stitch the text on either side of the pause together.
        self.buffer.lock().push(marker_event(&self.session_id, "Pause", self.started));
    }

    pub fn is_paused(&self) -> bool {
        self.privacy.lock().is_paused()
    }

    pub fn update_blocklist(&self, patterns: Vec<String>) {
        self.privacy.lock().update_blocklist(patterns);
    }

    pub fn state(&self) -> CaptureState {
        self.state.lock().clone()
    }
}

fn marker_event(session_id: &str, name: &str, started: Instant) -> KeyEvent {
    KeyEvent {
        session_id: session_id.to_string(),
        key_code: name.into(),
        event_type: MARKER_EVENT.into(),
        ts_monotonic: started.elapsed().as_secs_f64(),
        app_bundle: None,
        window_title_hash: None,
    }
}

/// Roll the buffered batch up into aggregates. `finish` also commits what the
/// inferrer is still holding (end of session).
fn flush_buffer(
    db_path: &std::path::Path,
    buffer: &Arc<Mutex<Vec<KeyEvent>>>,
    state: &Arc<Mutex<CaptureState>>,
    inferrer: &Arc<Mutex<Inferrer>>,
    session_id: &str,
    finish: bool,
) {
    // Hold the inferrer across drain + rollup so concurrent flushes (the
    // flush thread and `stop`) feed it batches in order.
    let mut inferrer = inferrer.lock();
    let batch: Vec<KeyEvent> = buffer.lock().drain(..).collect();
    if batch.is_empty() && !finish {
        return;
    }
    if let Ok(db) = Database::open(db_path) {
        let presses: Vec<KeyEvent> =
            batch.iter().filter(|e| e.event_type == "press").cloned().collect();
        // Only aggregates are persisted by default: the ordered keylog is
        // rolled up in memory and dropped. Users can opt in to keeping it.
        if !presses.is_empty() && queries::store_raw_events_enabled(db.conn()).unwrap_or(false) {
            let _ = queries::insert_events_batch(db.conn(), &presses);
        }
        // Feed the analytics pipeline so passive typing actually updates the
        // error profile (backspace-correction inference + bigram timing).
        let mut inference = typr_analytics::infer_batch(&mut inferrer, &batch);
        if finish {
            inferrer.finish(&mut inference);
        }
        let _ = typr_analytics::apply_inference(db.conn(), session_id, &inference);
        if !presses.is_empty() {
            let _ = queries::add_session_key_count(db.conn(), session_id, presses.len() as i64);
        }
    }
    state.lock().events_buffered = buffer.lock().len();
}

fn run_listen(
    stop: Arc<AtomicBool>,
    buffer: Arc<Mutex<Vec<KeyEvent>>>,
    state: Arc<Mutex<CaptureState>>,
    privacy: Arc<Mutex<PrivacyFilter>>,
    session_id: String,
    _db_path: std::path::PathBuf,
    started: Instant,
) -> Result<(), String> {
    let mut mods = Modifiers::default();
    let callback = move |event: rdev::Event| {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        // Track modifiers even while paused so they're never stuck "held".
        mods.update(&event.event_type);
        let key = match event.event_type {
            EventType::KeyPress(key) => key,
            EventType::ButtonPress(_) => {
                // A click may move the caret; inference must not pair keys
                // typed on either side of it.
                if !privacy.lock().is_paused() {
                    buffer.lock().push(marker_event(&session_id, "MouseClick", started));
                }
                return;
            }
            _ => return,
        };

        let title = active_window_title();
        let title_hash = {
            let filter = privacy.lock();
            if !filter.should_capture(title.as_deref()) {
                return;
            }
            title.as_deref().map(|t| filter.hash_title(t))
        };

        let key_str = key_to_string(key, &mods);

        buffer.lock().push(KeyEvent {
            session_id: session_id.clone(),
            key_code: key_str,
            event_type: "press".into(),
            ts_monotonic: started.elapsed().as_secs_f64(),
            app_bundle: None,
            window_title_hash: title_hash,
        });
        state.lock().events_buffered = buffer.lock().len();
    };

    rdev::listen(callback).map_err(|e| format!("rdev listen failed: {:?}", e))
}

fn active_window_title() -> Option<String> {
    active_win_pos_rs::get_active_window().ok().map(|w| w.title)
}

/// Modifier keys currently held, tracked from press/release events.
#[derive(Debug, Default)]
struct Modifiers {
    held: Vec<Key>,
}

impl Modifiers {
    fn update(&mut self, event: &EventType) {
        match *event {
            EventType::KeyPress(k) if is_modifier(k) && !self.held.contains(&k) => self.held.push(k),
            EventType::KeyRelease(k) => self.held.retain(|&h| h != k),
            _ => {}
        }
    }

    fn shift(&self) -> bool {
        self.held.iter().any(|k| matches!(k, Key::ShiftLeft | Key::ShiftRight))
    }

    /// Ctrl/Alt/Meta: the key is a shortcut, not text.
    fn chord(&self) -> bool {
        self.held.iter().any(|k| {
            matches!(
                k,
                Key::ControlLeft | Key::ControlRight | Key::Alt | Key::AltGr | Key::MetaLeft | Key::MetaRight
            )
        })
    }
}

fn is_modifier(key: Key) -> bool {
    matches!(
        key,
        Key::ShiftLeft
            | Key::ShiftRight
            | Key::ControlLeft
            | Key::ControlRight
            | Key::Alt
            | Key::AltGr
            | Key::MetaLeft
            | Key::MetaRight
    )
}

/// Name a key press the way `typr_analytics::Inferrer` expects: single
/// letters/digits for text, `" "` for space, and anything that isn't plain
/// text (punctuation, shortcuts, navigation) as a named key that breaks runs.
fn key_to_string(key: Key, mods: &Modifiers) -> String {
    if mods.chord() && !is_modifier(key) {
        // Shortcuts aren't typing (and Ctrl+C mustn't be logged as "c").
        // Ctrl/Alt+Backspace deletes a whole word.
        return if key == Key::Backspace { WORD_DELETE_KEY.into() } else { "Chord".into() };
    }
    if let Some(c) = key_to_char(key) {
        // Shift+digit types a symbol, not the digit.
        if mods.shift() && c.is_ascii_digit() {
            return "Symbol".into();
        }
        return c.to_string();
    }
    match key {
        Key::Backspace => "Backspace".into(),
        Key::Return => "Return".into(),
        Key::Tab => "Tab".into(),
        Key::Space => " ".into(),
        Key::Escape => "Escape".into(),
        Key::Delete => "Delete".into(),
        other => format!("{:?}", other),
    }
}

fn key_to_char(key: Key) -> Option<char> {
    use Key::*;
    let c = match key {
        KeyA => 'a',
        KeyB => 'b',
        KeyC => 'c',
        KeyD => 'd',
        KeyE => 'e',
        KeyF => 'f',
        KeyG => 'g',
        KeyH => 'h',
        KeyI => 'i',
        KeyJ => 'j',
        KeyK => 'k',
        KeyL => 'l',
        KeyM => 'm',
        KeyN => 'n',
        KeyO => 'o',
        KeyP => 'p',
        KeyQ => 'q',
        KeyR => 'r',
        KeyS => 's',
        KeyT => 't',
        KeyU => 'u',
        KeyV => 'v',
        KeyW => 'w',
        KeyX => 'x',
        KeyY => 'y',
        KeyZ => 'z',
        Num0 => '0',
        Num1 => '1',
        Num2 => '2',
        Num3 => '3',
        Num4 => '4',
        Num5 => '5',
        Num6 => '6',
        Num7 => '7',
        Num8 => '8',
        Num9 => '9',
        _ => return None,
    };
    Some(c)
}

impl Drop for CaptureHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(mods: &Modifiers, key: Key) -> String {
        key_to_string(key, mods)
    }

    #[test]
    fn key_names_follow_modifiers() {
        let mut mods = Modifiers::default();
        assert_eq!(name(&mods, Key::KeyA), "a");
        assert_eq!(name(&mods, Key::Num1), "1");
        assert_eq!(name(&mods, Key::Space), " ");
        assert_eq!(name(&mods, Key::Comma), "Comma");

        mods.update(&EventType::KeyPress(Key::ShiftLeft));
        assert_eq!(name(&mods, Key::KeyA), "a");
        assert_eq!(name(&mods, Key::Num1), "Symbol");
        mods.update(&EventType::KeyRelease(Key::ShiftLeft));

        mods.update(&EventType::KeyPress(Key::ControlLeft));
        mods.update(&EventType::KeyPress(Key::ControlLeft)); // auto-repeat
        assert_eq!(name(&mods, Key::Backspace), WORD_DELETE_KEY);
        assert_eq!(name(&mods, Key::KeyC), "Chord");
        assert_eq!(name(&mods, Key::ControlLeft), "ControlLeft");
        mods.update(&EventType::KeyRelease(Key::ControlLeft));
        assert_eq!(name(&mods, Key::Backspace), "Backspace");
        assert_eq!(name(&mods, Key::KeyC), "c");
    }
}
