use crate::privacy::PrivacyFilter;
use parking_lot::{Condvar, Mutex};
use rdev::{EventType, Key};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use typr_analytics::{Inference, Inferrer, MARKER_EVENT, WORD_DELETE_KEY};
use typr_db::{queries, Database, KeyEvent};

const FLUSH_INTERVAL: Duration = Duration::from_secs(3);
/// How often the focused window is re-checked against the blocklist.
const WINDOW_POLL_INTERVAL: Duration = Duration::from_millis(250);
/// After a click or app switch, give the OS a moment to move focus before
/// re-reading the window title.
const WINDOW_SETTLE_DELAY: Duration = Duration::from_millis(40);
/// A window decision older than this (seconds) is treated as unknown, so a
/// stalled poller fails closed.
const MAX_DECISION_AGE: f64 = 1.0;
/// Events kept for retry while the DB is failing; the oldest are dropped past this.
const MAX_PENDING_EVENTS: usize = 10_000;
const FINAL_FLUSH_ATTEMPTS: usize = 3;

#[derive(Debug, Clone, Default)]
pub struct CaptureState {
    pub running: bool,
    pub paused: bool,
    pub events_buffered: usize,
    pub session_id: Option<String>,
    /// Why the keyboard listener isn't receiving events (e.g. missing macOS
    /// Accessibility permission).
    pub error: Option<String>,
}

pub struct CaptureConfig {
    pub db_path: std::path::PathBuf,
    pub session_id: String,
}

/// One capture session. The OS keyboard hook is process-wide and outlives
/// sessions (`rdev::listen` can't be stopped); a session attaches its sink to
/// it on start and detaches on stop.
pub struct CaptureHandle {
    sink: Arc<Sink>,
    privacy: Arc<Mutex<PrivacyFilter>>,
    flush_signal: Arc<Signal>,
    flush_thread: Option<JoinHandle<()>>,
    poll_thread: Option<JoinHandle<()>>,
    running: bool,
}

impl CaptureHandle {
    pub fn start(config: CaptureConfig, blocklist: Vec<String>) -> Result<Self, String> {
        let db = Database::open(&config.db_path).map_err(|e| e.to_string())?;
        queries::create_session(db.conn(), &config.session_id, "passive")
            .map_err(|e| e.to_string())?;
        let salt = queries::get_or_create_title_hash_salt(db.conn()).map_err(|e| e.to_string())?;

        let sink = Arc::new(Sink::new(config.session_id.clone()));
        let privacy = Arc::new(Mutex::new(PrivacyFilter::new(blocklist, salt)));
        let flush_signal = Arc::new(Signal::default());

        let poll_thread = {
            let sink = sink.clone();
            let privacy = privacy.clone();
            thread::Builder::new()
                .name("typr-window-poll".into())
                .spawn(move || run_window_poller(&sink, &privacy))
                .map_err(|e| e.to_string())?
        };
        let flush_thread = {
            let (thread_sink, signal) = (sink.clone(), flush_signal.clone());
            let flusher = Flusher::new(config.session_id);
            let spawned = thread::Builder::new()
                .name("typr-flush".into())
                .spawn(move || run_flusher(&thread_sink, &signal, flusher, DbStore { db }));
            match spawned {
                Ok(t) => t,
                Err(e) => {
                    sink.window_signal.stop();
                    let _ = poll_thread.join();
                    return Err(e.to_string());
                }
            }
        };

        hook().attach(sink.clone());
        ensure_listening();

        Ok(Self {
            sink,
            privacy,
            flush_signal,
            flush_thread: Some(flush_thread),
            poll_thread: Some(poll_thread),
            running: true,
        })
    }

    /// Detach from the keyboard hook, flush what's buffered and end the
    /// session. Returns once the final flush is written (well under a second).
    pub fn stop(&mut self) {
        hook().detach(&self.sink);
        self.sink.window_signal.stop();
        self.flush_signal.stop();
        if let Some(t) = self.poll_thread.take() {
            let _ = t.join();
        }
        if let Some(t) = self.flush_thread.take() {
            let _ = t.join();
        }
        self.running = false;
    }

    /// Pausing also discards keys not yet written (the last few seconds,
    /// plus any batch awaiting retry): the user may be pausing because of
    /// what they just typed.
    pub fn set_paused(&self, paused: bool) {
        self.sink.paused.store(paused, Ordering::SeqCst);
        self.sink.forget();
        self.flush_signal.wake();
    }

    pub fn is_paused(&self) -> bool {
        self.sink.paused.load(Ordering::SeqCst)
    }

    pub fn update_blocklist(&self, patterns: Vec<String>) {
        self.privacy.lock().update_blocklist(patterns);
        // Unwritten keys may be from a window that is now blocked (we only
        // have title hashes, so can't tell): drop them all, and fail closed
        // until the poller has re-checked the window.
        self.sink.forget();
        self.flush_signal.wake();
    }

    pub fn state(&self) -> CaptureState {
        CaptureState {
            running: self.running,
            paused: self.is_paused(),
            events_buffered: self.sink.buffered(),
            session_id: Some(self.sink.session_id.clone()),
            error: if self.running { hook().error() } else { None },
        }
    }
}

impl Drop for CaptureHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Stop/wake flags a worker thread waits on, so it reacts promptly instead
/// of sleeping blind.
#[derive(Default)]
struct Signal {
    state: Mutex<SignalState>,
    cv: Condvar,
}

#[derive(Default)]
struct SignalState {
    stop: bool,
    wake: bool,
}

#[derive(Debug, PartialEq)]
enum Wake {
    Stop,
    Woken,
    Timeout,
}

impl Signal {
    fn wait(&self, timeout: Duration) -> Wake {
        let mut s = self.state.lock();
        if !s.stop && !s.wake {
            self.cv.wait_for(&mut s, timeout);
        }
        if s.stop {
            Wake::Stop
        } else if std::mem::take(&mut s.wake) {
            Wake::Woken
        } else {
            Wake::Timeout
        }
    }

    fn wake(&self) {
        self.state.lock().wake = true;
        self.cv.notify_all();
    }

    fn stop(&self) {
        self.state.lock().stop = true;
        self.cv.notify_all();
    }
}

/// Whether keys typed in the focused window may be captured. Kept current by
/// the window poller so the hook callback never queries the OS itself.
#[derive(Debug, Clone, PartialEq)]
enum WindowDecision {
    /// Not known yet, or possibly stale: fail closed.
    Unknown,
    Blocked,
    /// Capture, tagged with the salted window-title hash.
    Capture(String),
}

/// The poller's latest decision, and when (session seconds) it read the title.
struct CachedWindow {
    decision: WindowDecision,
    checked_at: f64,
}

/// Captured events not yet handed to the flusher.
#[derive(Default)]
struct Buffer {
    events: Vec<KeyEvent>,
    /// Keys typed after this (session seconds) haven't been re-checked by
    /// the poller: they are not flushed until it confirms the same window.
    confirmed_until: f64,
    /// Bumped by `Sink::forget`, telling the flusher to drop its retry batch.
    discards: u64,
}

/// Per-session destination for hook events.
///
/// A key is only kept if the cached decision allowed its window when it was
/// typed, and the next poll still saw that window.
struct Sink {
    session_id: String,
    /// Origin of `ts_monotonic` for every event in this session.
    started: Instant,
    paused: AtomicBool,
    window: Mutex<CachedWindow>,
    /// Bumped (under the `window` lock) on every invalidation, so the poller
    /// can't overwrite one with a decision about the previous window.
    window_generation: AtomicU64,
    /// Wakes (or stops) the window poller.
    window_signal: Signal,
    buffer: Mutex<Buffer>,
    /// Events the flusher is holding for retry after a DB error.
    retrying: AtomicUsize,
}

impl Sink {
    fn new(session_id: String) -> Self {
        Self {
            session_id,
            started: Instant::now(),
            paused: AtomicBool::new(false),
            window: Mutex::new(CachedWindow {
                decision: WindowDecision::Unknown,
                checked_at: 0.0,
            }),
            window_generation: AtomicU64::new(0),
            window_signal: Signal::default(),
            buffer: Mutex::new(Buffer::default()),
            retrying: AtomicUsize::new(0),
        }
    }

    /// Seconds since the session started (the `ts_monotonic` clock).
    fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    fn marker(&self, name: &str, ts_monotonic: f64) -> KeyEvent {
        KeyEvent {
            session_id: self.session_id.clone(),
            key_code: name.into(),
            event_type: MARKER_EVENT.into(),
            ts_monotonic,
            app_bundle: None,
            window_title_hash: None,
        }
    }

    /// Append an event unless paused. The timestamp is taken, and `paused`
    /// checked, under the buffer lock:
    /// - `confirm` can't judge past a key's timestamp before the key is in
    ///   the buffer (it would then be flushed without ever being judged);
    /// - `forget` (after `paused` is set) can't miss a key still in flight.
    fn push(&self, build: impl FnOnce(f64) -> KeyEvent) {
        let mut b = self.buffer.lock();
        if self.paused.load(Ordering::SeqCst) {
            return;
        }
        let event = build(self.now());
        b.events.push(event);
    }

    /// Hand the flusher every event the poller has confirmed, plus the
    /// discard count. Unconfirmed keys stay until the next poll judges them.
    fn take_confirmed(&self) -> (Vec<KeyEvent>, u64) {
        let mut b = self.buffer.lock();
        let until = b.confirmed_until;
        let n = b.events.partition_point(|e| e.ts_monotonic <= until);
        (b.events.drain(..n).collect(), b.discards)
    }

    fn buffered(&self) -> usize {
        self.buffer.lock().events.len() + self.retrying.load(Ordering::Relaxed)
    }

    /// Focus may have moved: stop capturing until the poller re-checks, and
    /// ask it to do so now.
    fn invalidate_window(&self) {
        let mut window = self.window.lock();
        window.decision = WindowDecision::Unknown;
        self.window_generation.fetch_add(1, Ordering::SeqCst);
        drop(window);
        self.window_signal.wake();
    }

    /// Store the poller's decision unless the window was invalidated since
    /// `generation` was read (the decision may be about the old window).
    fn store_window(&self, generation: u64, decision: WindowDecision, checked_at: f64) -> bool {
        let mut window = self.window.lock();
        if self.window_generation.load(Ordering::SeqCst) != generation {
            return false;
        }
        *window = CachedWindow {
            decision,
            checked_at,
        };
        true
    }

    /// Judge the keys typed since the last poll against what this poll saw
    /// at `checked_at`: keep those tagged with the same allowed window, and
    /// drop the rest (focus moved, or the window is now blocked or unknown).
    fn confirm(&self, checked_at: f64, decision: &WindowDecision) {
        let mut b = self.buffer.lock();
        let from = b.confirmed_until;
        b.events.retain(|e| {
            let judged = e.event_type == "press" && e.ts_monotonic > from && e.ts_monotonic <= checked_at;
            !judged || matches!(decision, WindowDecision::Capture(h) if e.window_title_hash.as_ref() == Some(h))
        });
        b.confirmed_until = from.max(checked_at);
    }

    /// Drop every key not yet written (buffered here and, via the flusher,
    /// any batch awaiting retry) and fail closed until the next poll.
    fn forget(&self) {
        self.invalidate_window();
        let mut b = self.buffer.lock();
        b.events.clear();
        b.discards += 1;
    }

    /// Runs on the OS hook thread, so it must stay O(1): no DB, no window
    /// queries, only short uncontended locks.
    fn on_event(&self, event: &EventType, mods: &Modifiers) {
        let key = match *event {
            EventType::KeyPress(key) => key,
            EventType::ButtonPress(_) => {
                // A click may focus another window.
                self.invalidate_window();
                // It may also move the caret; inference must not pair keys
                // typed on either side of it.
                self.push(|ts| self.marker("MouseClick", ts));
                return;
            }
            // Alt/Cmd/Win release ends an app switch (Alt+Tab, Cmd+Tab, ...).
            EventType::KeyRelease(Key::Alt | Key::MetaLeft | Key::MetaRight) => {
                self.invalidate_window();
                return;
            }
            _ => return,
        };
        if self.paused.load(Ordering::Relaxed) {
            return;
        }
        let title_hash = {
            let window = self.window.lock();
            match &window.decision {
                // A stale decision (poller stalled) counts as unknown.
                WindowDecision::Capture(hash)
                    if self.now() - window.checked_at <= MAX_DECISION_AGE =>
                {
                    hash.clone()
                }
                _ => return,
            }
        };
        self.push(|ts_monotonic| KeyEvent {
            session_id: self.session_id.clone(),
            key_code: key_to_string(key, mods),
            event_type: "press".into(),
            ts_monotonic,
            app_bundle: None,
            window_title_hash: Some(title_hash),
        });
    }
}

/// Process-wide keyboard hook: forwards events to the attached sink while
/// enabled, and drops them otherwise.
struct Hook {
    enabled: AtomicBool,
    sink: Mutex<Option<Arc<Sink>>>,
    listener: Mutex<ListenerStatus>,
}

enum ListenerStatus {
    Idle,
    Running,
    Failed(String),
}

impl Hook {
    fn new() -> Self {
        Self {
            enabled: AtomicBool::new(false),
            sink: Mutex::new(None),
            listener: Mutex::new(ListenerStatus::Idle),
        }
    }

    fn attach(&self, sink: Arc<Sink>) {
        *self.sink.lock() = Some(sink);
        self.enabled.store(true, Ordering::SeqCst);
    }

    /// Detach `sink` if it's still the attached one (a newer session may
    /// already have replaced it).
    fn detach(&self, sink: &Arc<Sink>) {
        let mut current = self.sink.lock();
        if current.as_ref().is_some_and(|s| Arc::ptr_eq(s, sink)) {
            self.enabled.store(false, Ordering::SeqCst);
            *current = None;
        }
    }

    fn handle(&self, event: &EventType, mods: &mut Modifiers) {
        // Track modifiers even while disabled so they're never stuck "held".
        mods.update(event);
        if !self.enabled.load(Ordering::SeqCst) {
            return;
        }
        let sink = self.sink.lock().clone();
        if let Some(sink) = sink {
            sink.on_event(event, mods);
        }
    }

    fn error(&self) -> Option<String> {
        match &*self.listener.lock() {
            ListenerStatus::Failed(e) => Some(e.clone()),
            _ => None,
        }
    }
}

fn hook() -> &'static Hook {
    static HOOK: OnceLock<Hook> = OnceLock::new();
    HOOK.get_or_init(Hook::new)
}

/// Start the process-wide listener thread unless it's already running. A
/// listener that failed (e.g. macOS permission missing, since granted) is
/// retried; a running one is never duplicated.
fn ensure_listening() {
    let mut status = hook().listener.lock();
    if matches!(*status, ListenerStatus::Running) {
        return;
    }
    *status = ListenerStatus::Running;
    let spawned = thread::Builder::new()
        .name("typr-key-hook".into())
        .spawn(|| {
            let hook = hook();
            let mut mods = Modifiers::default();
            let result = rdev::listen(move |event| hook.handle(&event.event_type, &mut mods));
            let msg = match result {
                Err(e) => listen_error_message(&format!("{e:?}")),
                Ok(()) => {
                    "Keyboard listener stopped unexpectedly. Turn capture off and on to retry."
                        .into()
                }
            };
            eprintln!("typr: {msg}");
            *hook.listener.lock() = ListenerStatus::Failed(msg);
        });
    if let Err(e) = spawned {
        *status = ListenerStatus::Failed(listen_error_message(&e.to_string()));
    }
}

fn listen_error_message(cause: &str) -> String {
    if cfg!(target_os = "macos") {
        format!(
            "Keyboard capture could not start ({cause}). Allow Typr in System Settings → Privacy & Security → \
             Accessibility and Input Monitoring, then turn capture off and on."
        )
    } else {
        format!("Keyboard capture could not start ({cause}). Turn capture off and on to retry.")
    }
}

/// Keep `sink.window` current: re-check every tick, and shortly after the
/// hook reports a click or app switch.
fn run_window_poller(sink: &Sink, privacy: &Mutex<PrivacyFilter>) {
    loop {
        // Read before the title: an invalidation after this point wins, and
        // its wake makes us re-check shortly.
        let generation = sink.window_generation.load(Ordering::SeqCst);
        let checked_at = sink.now();
        let title = active_window_title();
        let decision = decide_window(&privacy.lock(), title.as_deref());
        sink.confirm(checked_at, &decision);
        sink.store_window(generation, decision, checked_at);
        match sink.window_signal.wait(WINDOW_POLL_INTERVAL) {
            Wake::Stop => return,
            Wake::Woken => thread::sleep(WINDOW_SETTLE_DELAY),
            Wake::Timeout => {}
        }
    }
}

fn decide_window(filter: &PrivacyFilter, title: Option<&str>) -> WindowDecision {
    match title {
        None => WindowDecision::Unknown,
        Some(t) if filter.should_capture(Some(t)) => WindowDecision::Capture(filter.hash_title(t)),
        Some(_) => WindowDecision::Blocked,
    }
}

fn active_window_title() -> Option<String> {
    active_win_pos_rs::get_active_window().ok().map(|w| w.title)
}

/// Where flushed batches are written; a trait so the flush loop can be
/// tested without a database.
trait Store {
    fn write(
        &mut self,
        session_id: &str,
        events: &[KeyEvent],
        inference: &Inference,
    ) -> Result<(), String>;
    fn end_session(&mut self, session_id: &str) -> Result<(), String>;
}

/// The flush thread's own connection, reused for every batch.
struct DbStore {
    db: Database,
}

impl Store for DbStore {
    /// All of a batch's writes commit together or not at all, so a failed
    /// batch can be retried without double counting.
    fn write(
        &mut self,
        session_id: &str,
        events: &[KeyEvent],
        inference: &Inference,
    ) -> Result<(), String> {
        let conn = self.db.conn();
        let presses: Vec<KeyEvent> = events
            .iter()
            .filter(|e| e.event_type == "press")
            .cloned()
            .collect();
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        // Only aggregates are persisted by default: the ordered keylog is
        // rolled up in memory and dropped. Users can opt in to keeping it.
        if !presses.is_empty()
            && queries::store_raw_events_enabled(conn).map_err(|e| e.to_string())?
        {
            queries::insert_events_batch(conn, &presses).map_err(|e| e.to_string())?;
        }
        typr_analytics::apply_inference(conn, session_id, inference)?;
        if !presses.is_empty() {
            queries::add_session_key_count(conn, session_id, presses.len() as i64)
                .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())
    }

    fn end_session(&mut self, session_id: &str) -> Result<(), String> {
        queries::end_session(self.db.conn(), session_id).map_err(|e| e.to_string())
    }
}

/// Rolls captured events up into aggregates, carrying inference state across
/// batches. A batch that fails to write is kept and retried with the next one.
struct Flusher {
    session_id: String,
    inferrer: Inferrer,
    pending: Vec<KeyEvent>,
    /// Last `Buffer::discards` seen.
    discards: u64,
}

impl Flusher {
    fn new(session_id: String) -> Self {
        Self {
            session_id,
            inferrer: Inferrer::new(),
            pending: Vec::new(),
            discards: 0,
        }
    }

    /// Forget unwritten keys: the retry batch and the word in progress.
    fn discard(&mut self) {
        self.pending.clear();
        self.inferrer = Inferrer::new();
    }

    /// Write `new` (after anything pending). `finish` also commits the word
    /// still being typed (end of session).
    fn flush(
        &mut self,
        new: Vec<KeyEvent>,
        finish: bool,
        store: &mut impl Store,
    ) -> Result<(), String> {
        self.pending.extend(new);
        cap_pending(&mut self.pending);
        if self.pending.is_empty() && !finish {
            return Ok(());
        }
        // Infer on a copy: if the write fails, the inferrer must not have
        // seen the batch it will be fed again on retry.
        let mut inferrer = self.inferrer.clone();
        let mut inference = typr_analytics::infer_batch(&mut inferrer, &self.pending);
        if finish {
            inferrer.finish(&mut inference);
        }
        store.write(&self.session_id, &self.pending, &inference)?;
        self.inferrer = inferrer;
        self.pending.clear();
        Ok(())
    }
}

/// Bound the retry buffer, dropping the oldest events. A marker replaces
/// them so inference doesn't pair keys across the gap.
fn cap_pending(pending: &mut Vec<KeyEvent>) {
    if pending.len() <= MAX_PENDING_EVENTS {
        return;
    }
    let excess = pending.len() - MAX_PENDING_EVENTS;
    pending.drain(..=excess);
    let first = &pending[0];
    let gap = KeyEvent {
        session_id: first.session_id.clone(),
        key_code: "Dropped".into(),
        event_type: MARKER_EVENT.into(),
        ts_monotonic: first.ts_monotonic,
        app_bundle: None,
        window_title_hash: None,
    };
    pending.insert(0, gap);
}

/// Flush every `FLUSH_INTERVAL`, promptly when woken (pause), and one last
/// time (ending the session) when stopped.
fn run_flusher(sink: &Sink, signal: &Signal, mut flusher: Flusher, mut store: impl Store) {
    loop {
        let stopping = signal.wait(FLUSH_INTERVAL) == Wake::Stop;
        flush_tick(sink, &mut flusher, &mut store, stopping);
        if stopping {
            if let Err(e) = store.end_session(&flusher.session_id) {
                eprintln!("typr: could not end capture session: {e}");
            }
            return;
        }
    }
}

/// Write the events the poller has confirmed. Unconfirmed keys are left in
/// the sink (and dropped with it when stopping).
fn flush_tick(sink: &Sink, flusher: &mut Flusher, store: &mut impl Store, stopping: bool) {
    let (mut batch, discards) = sink.take_confirmed();
    if discards != flusher.discards {
        flusher.discard();
        flusher.discards = discards;
    }
    let attempts = if stopping { FINAL_FLUSH_ATTEMPTS } else { 1 };
    for attempt in 1..=attempts {
        match flusher.flush(std::mem::take(&mut batch), stopping, store) {
            Ok(()) => break,
            Err(e) => {
                eprintln!(
                    "typr: capture flush failed, {} events kept for retry: {e}",
                    flusher.pending.len()
                );
                if attempt < attempts {
                    thread::sleep(Duration::from_millis(100));
                }
            }
        }
    }
    sink.retrying
        .store(flusher.pending.len(), Ordering::Relaxed);
}

/// Modifier keys currently held, tracked from press/release events.
#[derive(Debug, Default)]
struct Modifiers {
    held: Vec<Key>,
}

impl Modifiers {
    fn update(&mut self, event: &EventType) {
        match *event {
            EventType::KeyPress(k) if is_modifier(k) && !self.held.contains(&k) => {
                self.held.push(k)
            }
            EventType::KeyRelease(k) => self.held.retain(|&h| h != k),
            _ => {}
        }
    }

    fn shift(&self) -> bool {
        self.held
            .iter()
            .any(|k| matches!(k, Key::ShiftLeft | Key::ShiftRight))
    }

    /// Ctrl/Alt/Meta: the key is a shortcut, not text.
    fn chord(&self) -> bool {
        self.held.iter().any(|k| {
            matches!(
                k,
                Key::ControlLeft
                    | Key::ControlRight
                    | Key::Alt
                    | Key::AltGr
                    | Key::MetaLeft
                    | Key::MetaRight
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
        return if key == Key::Backspace {
            WORD_DELETE_KEY.into()
        } else {
            "Chord".into()
        };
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

    fn capturing_sink() -> Arc<Sink> {
        let sink = Arc::new(Sink::new("s".into()));
        set_window(&sink, WindowDecision::Capture("hash".into()));
        sink
    }

    /// Cache a decision without judging buffered keys (poller mid-cycle).
    fn set_window(sink: &Sink, decision: WindowDecision) {
        let generation = sink.window_generation.load(Ordering::SeqCst);
        assert!(sink.store_window(generation, decision, sink.now()));
    }

    /// One full poller cycle that saw `decision`.
    fn poll(sink: &Sink, decision: WindowDecision) {
        let generation = sink.window_generation.load(Ordering::SeqCst);
        let checked_at = sink.now();
        sink.confirm(checked_at, &decision);
        sink.store_window(generation, decision, checked_at);
    }

    fn window(sink: &Sink) -> WindowDecision {
        sink.window.lock().decision.clone()
    }

    /// Everything buffered, confirmed or not.
    fn drain(sink: &Sink) -> Vec<KeyEvent> {
        std::mem::take(&mut sink.buffer.lock().events)
    }

    fn presses(events: &[KeyEvent]) -> Vec<&str> {
        events
            .iter()
            .filter(|e| e.event_type == "press")
            .map(|e| e.key_code.as_str())
            .collect()
    }

    fn press(hook: &Hook, mods: &mut Modifiers, key: Key) {
        hook.handle(&EventType::KeyPress(key), mods);
    }

    #[test]
    fn hook_forwards_only_while_a_sink_is_attached() {
        let hook = Hook::new();
        let mut mods = Modifiers::default();
        let a = capturing_sink();

        press(&hook, &mut mods, Key::KeyA);
        hook.attach(a.clone());
        press(&hook, &mut mods, Key::KeyA);
        assert_eq!(a.buffered(), 1);
        assert_eq!(drain(&a)[0].window_title_hash.as_deref(), Some("hash"));

        hook.detach(&a);
        press(&hook, &mut mods, Key::KeyA);
        assert_eq!(a.buffered(), 0);

        // Restart: the new session gets the events; a late detach of the old
        // one must not unhook it.
        let b = capturing_sink();
        hook.attach(b.clone());
        hook.detach(&a);
        press(&hook, &mut mods, Key::KeyB);
        assert_eq!(a.buffered(), 0);
        assert_eq!(drain(&b)[0].key_code, "b");
    }

    #[test]
    fn nothing_is_captured_between_stop_and_the_next_sessions_first_poll() {
        let hook = Hook::new();
        let mut mods = Modifiers::default();
        let old = capturing_sink();
        hook.attach(old.clone());
        hook.detach(&old);
        press(&hook, &mut mods, Key::KeyA); // stopped: nowhere to go
        assert_eq!(old.buffered(), 0);

        // A new session starts with no window decision, even though the old
        // one had allowed the window.
        let new = Arc::new(Sink::new("s2".into()));
        hook.attach(new.clone());
        press(&hook, &mut mods, Key::KeyB);
        assert_eq!(new.buffered(), 0);

        poll(&new, WindowDecision::Capture("hash".into()));
        press(&hook, &mut mods, Key::KeyC);
        assert_eq!(presses(&drain(&new)), ["c"]);
    }

    #[test]
    fn modifiers_are_tracked_while_disabled() {
        let hook = Hook::new();
        let mut mods = Modifiers::default();
        hook.handle(&EventType::KeyPress(Key::ControlLeft), &mut mods);
        let sink = capturing_sink();
        hook.attach(sink.clone());
        press(&hook, &mut mods, Key::KeyC);
        assert_eq!(drain(&sink)[0].key_code, "Chord");
    }

    #[test]
    fn unknown_window_before_the_first_poll_drops_keys() {
        let sink = Sink::new("s".into());
        sink.on_event(&EventType::KeyPress(Key::KeyA), &Modifiers::default());
        assert_eq!(sink.buffered(), 0);
    }

    #[test]
    fn sink_fails_closed_and_respects_pause() {
        let mods = Modifiers::default();
        let sink = capturing_sink();
        let key = EventType::KeyPress(Key::KeyA);

        set_window(&sink, WindowDecision::Unknown);
        sink.on_event(&key, &mods);
        set_window(&sink, WindowDecision::Blocked);
        sink.on_event(&key, &mods);
        assert_eq!(sink.buffered(), 0);

        set_window(&sink, WindowDecision::Capture("h".into()));
        sink.paused.store(true, Ordering::SeqCst);
        sink.on_event(&key, &mods);
        assert_eq!(sink.buffered(), 0);
    }

    #[test]
    fn stale_decision_from_a_stalled_poller_drops_keys() {
        let sink = Sink::new("s".into());
        let generation = sink.window_generation.load(Ordering::SeqCst);
        let long_ago = sink.now() - MAX_DECISION_AGE - 1.0;
        sink.store_window(generation, WindowDecision::Capture("h".into()), long_ago);
        sink.on_event(&EventType::KeyPress(Key::KeyA), &Modifiers::default());
        assert_eq!(sink.buffered(), 0);
    }

    #[test]
    fn keys_are_flushed_only_after_a_poll_confirms_their_window() {
        let mods = Modifiers::default();
        let sink = capturing_sink();
        sink.on_event(&EventType::KeyPress(Key::KeyA), &mods);
        assert!(sink.take_confirmed().0.is_empty());

        poll(&sink, WindowDecision::Capture("hash".into()));
        assert_eq!(presses(&sink.take_confirmed().0), ["a"]);
    }

    #[test]
    fn keys_typed_before_an_unnoticed_window_switch_are_dropped() {
        // The cache still says "hash" when the user switches (no click or
        // Alt/Cmd) and types; the next poll sees another window.
        for seen in [
            WindowDecision::Capture("other".into()),
            WindowDecision::Blocked,
            WindowDecision::Unknown,
        ] {
            let mods = Modifiers::default();
            let sink = capturing_sink();
            sink.on_event(&EventType::KeyPress(Key::KeyA), &mods);
            sink.on_event(&EventType::ButtonPress(rdev::Button::Left), &mods);
            poll(&sink, seen.clone());
            let events = drain(&sink);
            assert!(
                presses(&events).is_empty(),
                "kept keys after poll saw {seen:?}"
            );
            assert_eq!(events.len(), 1, "the click marker stays");
        }
    }

    #[test]
    fn unconfirmed_keys_are_not_written_at_stop() {
        let mods = Modifiers::default();
        let sink = capturing_sink();
        sink.on_event(&EventType::KeyPress(Key::KeyA), &mods);
        poll(&sink, WindowDecision::Capture("hash".into()));
        sink.on_event(&EventType::KeyPress(Key::KeyB), &mods); // after the last poll

        let mut store = FakeStore::default();
        flush_tick(&sink, &mut Flusher::new("s".into()), &mut store, true);
        assert_eq!(presses(&store.written.lock()), ["a"]);
    }

    #[test]
    fn forget_drops_buffered_keys_and_fails_closed() {
        // Used on pause and on blocklist change.
        let mods = Modifiers::default();
        let sink = capturing_sink();
        sink.on_event(&EventType::KeyPress(Key::KeyA), &mods);
        poll(&sink, WindowDecision::Capture("hash".into()));
        sink.on_event(&EventType::KeyPress(Key::KeyB), &mods);

        sink.forget();
        assert_eq!(sink.buffered(), 0);
        assert_eq!(window(&sink), WindowDecision::Unknown);
        assert_eq!(sink.window_signal.wait(Duration::ZERO), Wake::Woken);
        sink.on_event(&EventType::KeyPress(Key::KeyC), &mods);
        assert_eq!(sink.buffered(), 0);
    }

    #[test]
    fn forget_drops_the_retry_batch_and_word_in_progress() {
        let sink = capturing_sink();
        let mut store = FakeStore::default();
        let mut flusher = Flusher::new("s".into());

        // A batch fails to write and is held for retry.
        put(&sink, key("a", 0.0));
        poll(&sink, WindowDecision::Capture("h".into()));
        store.fail.store(true, Ordering::SeqCst);
        flush_tick(&sink, &mut flusher, &mut store, false);
        assert_eq!(flusher.pending.len(), 1);

        // Pause / blocklist change: the next tick drops it instead of retrying.
        sink.forget();
        store.fail.store(false, Ordering::SeqCst);
        flush_tick(&sink, &mut flusher, &mut store, true);
        assert!(flusher.pending.is_empty());
        assert!(store.written.lock().is_empty());
        assert_eq!(sink.buffered(), 0);
        assert_eq!(
            format!("{:?}", flusher.inferrer),
            format!("{:?}", Inferrer::new())
        );
    }

    #[test]
    fn click_or_app_switch_invalidates_the_window() {
        let mods = Modifiers::default();
        let sink = capturing_sink();
        sink.on_event(&EventType::ButtonPress(rdev::Button::Left), &mods);
        assert_eq!(window(&sink), WindowDecision::Unknown);
        assert_eq!(drain(&sink)[0].key_code, "MouseClick");
        // The poller is asked to re-check right away.
        assert_eq!(sink.window_signal.wait(Duration::ZERO), Wake::Woken);

        set_window(&sink, WindowDecision::Capture("h".into()));
        sink.on_event(&EventType::KeyRelease(Key::Alt), &mods);
        assert_eq!(window(&sink), WindowDecision::Unknown);
    }

    #[test]
    fn stale_poll_cannot_overwrite_an_invalidation() {
        let sink = capturing_sink();
        // Poller reads the generation and title, then a click lands.
        let generation = sink.window_generation.load(Ordering::SeqCst);
        sink.invalidate_window();
        assert!(!sink.store_window(
            generation,
            WindowDecision::Capture("old".into()),
            sink.now()
        ));
        assert_eq!(window(&sink), WindowDecision::Unknown);

        let generation = sink.window_generation.load(Ordering::SeqCst);
        assert!(sink.store_window(
            generation,
            WindowDecision::Capture("new".into()),
            sink.now()
        ));
        assert_eq!(window(&sink), WindowDecision::Capture("new".into()));
    }

    #[test]
    fn push_is_stamped_after_the_last_poll_and_refused_once_paused() {
        let sink = capturing_sink();
        poll(&sink, WindowDecision::Capture("hash".into()));
        let confirmed = sink.buffer.lock().confirmed_until;
        sink.push(|ts| sink.marker("MouseClick", ts));
        let ts = sink.buffer.lock().events[0].ts_monotonic;
        assert!(ts >= confirmed, "a late push must stay unjudged");

        // A key that passed the early `paused` check but pushes after the
        // pause (and its `forget`) must not land in the buffer.
        sink.paused.store(true, Ordering::SeqCst);
        sink.forget();
        sink.push(|ts| sink.marker("MouseClick", ts));
        assert_eq!(sink.buffered(), 0);
    }

    #[test]
    fn window_decision_fails_closed() {
        let filter = PrivacyFilter::new(vec!["1password".into()], "salt".into());
        assert_eq!(decide_window(&filter, None), WindowDecision::Unknown);
        assert_eq!(
            decide_window(&filter, Some("1Password")),
            WindowDecision::Blocked
        );
        assert_eq!(
            decide_window(&filter, Some("notes.md")),
            WindowDecision::Capture(filter.hash_title("notes.md"))
        );
    }

    /// Records writes; fails while `fail` is set.
    #[derive(Clone, Default)]
    struct FakeStore {
        fail: Arc<AtomicBool>,
        written: Arc<Mutex<Vec<KeyEvent>>>,
        attempts: Arc<AtomicUsize>,
        ended: Arc<AtomicBool>,
    }

    impl Store for FakeStore {
        fn write(&mut self, _: &str, events: &[KeyEvent], _: &Inference) -> Result<(), String> {
            self.attempts.fetch_add(1, Ordering::SeqCst);
            if self.fail.load(Ordering::SeqCst) {
                return Err("disk I/O error".into());
            }
            self.written.lock().extend_from_slice(events);
            Ok(())
        }

        fn end_session(&mut self, _: &str) -> Result<(), String> {
            self.ended.store(true, Ordering::SeqCst);
            Ok(())
        }
    }

    /// Buffer an event with a fixed timestamp (`Sink::push` stamps its own).
    fn put(sink: &Sink, event: KeyEvent) {
        sink.buffer.lock().events.push(event);
    }

    fn key(code: &str, ts: f64) -> KeyEvent {
        KeyEvent {
            session_id: "s".into(),
            key_code: code.into(),
            event_type: "press".into(),
            ts_monotonic: ts,
            app_bundle: None,
            window_title_hash: Some("h".into()),
        }
    }

    #[test]
    fn failed_batch_is_retried_with_the_next_one() {
        let mut store = FakeStore::default();
        let mut flusher = Flusher::new("s".into());

        store.fail.store(true, Ordering::SeqCst);
        assert!(flusher
            .flush(vec![key("a", 0.0), key("b", 0.1)], false, &mut store)
            .is_err());
        assert_eq!(flusher.pending.len(), 2);

        store.fail.store(false, Ordering::SeqCst);
        flusher
            .flush(vec![key("c", 0.2)], false, &mut store)
            .unwrap();
        assert!(flusher.pending.is_empty());
        let codes: Vec<String> = store
            .written
            .lock()
            .iter()
            .map(|e| e.key_code.clone())
            .collect();
        assert_eq!(codes, ["a", "b", "c"]);
    }

    #[test]
    fn failed_batch_does_not_advance_inference() {
        // Same events, one run with a failure first: both must infer the same.
        let events = || vec![key("t", 0.0), key("h", 0.1), key("e", 0.2), key(" ", 0.3)];
        let mut ok_store = FakeStore::default();
        let mut clean = Flusher::new("s".into());
        clean.flush(events(), true, &mut ok_store).unwrap();

        let mut flaky = FakeStore::default();
        let mut retried = Flusher::new("s".into());
        flaky.fail.store(true, Ordering::SeqCst);
        let _ = retried.flush(events(), false, &mut flaky);
        flaky.fail.store(false, Ordering::SeqCst);
        retried.flush(vec![], true, &mut flaky).unwrap();

        assert_eq!(
            format!("{:?}", clean.inferrer),
            format!("{:?}", retried.inferrer)
        );
    }

    #[test]
    fn retry_buffer_is_bounded_dropping_oldest() {
        let mut store = FakeStore::default();
        store.fail.store(true, Ordering::SeqCst);
        let mut flusher = Flusher::new("s".into());
        let events: Vec<KeyEvent> = (0..MAX_PENDING_EVENTS + 5)
            .map(|i| key(&i.to_string(), i as f64))
            .collect();
        let _ = flusher.flush(events, false, &mut store);

        assert_eq!(flusher.pending.len(), MAX_PENDING_EVENTS);
        assert_eq!(flusher.pending[0].event_type, MARKER_EVENT);
        assert_eq!(flusher.pending[1].key_code, "6");
        assert_eq!(
            flusher.pending.last().unwrap().key_code,
            (MAX_PENDING_EVENTS + 4).to_string()
        );
    }

    #[test]
    fn db_batch_commits_all_or_nothing() {
        let dir = std::env::temp_dir().join(format!("typr-capture-test-{}", std::process::id()));
        let mut store = DbStore {
            db: Database::open(dir.join("t.db")).unwrap(),
        };
        let bigrams = |store: &DbStore| -> i64 {
            store
                .db
                .conn()
                .query_row("SELECT COUNT(*) FROM bigram_stats", [], |r| r.get(0))
                .unwrap()
        };
        let events = vec![key("t", 0.0), key("h", 0.1), key("e", 0.2), key(" ", 0.3)];
        let mut inferrer = Inferrer::new();
        let mut inference = typr_analytics::infer_batch(&mut inferrer, &events);
        inferrer.finish(&mut inference);
        assert!(!inference.attempts.is_empty());

        // The key-count update fails after the bigrams were written: nothing sticks.
        store
            .db
            .conn()
            .execute_batch("DROP TABLE sessions")
            .unwrap();
        assert!(store.write("s", &events, &inference).is_err());
        assert_eq!(bigrams(&store), 0);

        store
            .db
            .conn()
            .execute_batch("CREATE TABLE sessions (id TEXT, key_count INTEGER)")
            .unwrap();
        store.write("s", &events, &inference).unwrap();
        assert!(bigrams(&store) > 0);

        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn stop_wakes_the_flusher_promptly_and_writes_the_tail() {
        let sink = Arc::new(Sink::new("s".into()));
        let signal = Arc::new(Signal::default());
        let store = FakeStore::default();
        let thread = {
            let (sink, signal, store) = (sink.clone(), signal.clone(), store.clone());
            thread::spawn(move || run_flusher(&sink, &signal, Flusher::new("s".into()), store))
        };
        thread::sleep(Duration::from_millis(50));
        put(&sink, key("a", 0.0));

        let t = Instant::now();
        signal.stop();
        thread.join().unwrap();
        assert!(
            t.elapsed() < Duration::from_millis(500),
            "stop took {:?}",
            t.elapsed()
        );
        assert_eq!(store.written.lock().len(), 1);
        assert!(store.ended.load(Ordering::SeqCst));
    }

    #[test]
    fn wake_flushes_without_waiting_for_the_interval() {
        let sink = Arc::new(Sink::new("s".into()));
        let signal = Arc::new(Signal::default());
        let store = FakeStore::default();
        let thread = {
            let (sink, signal, store) = (sink.clone(), signal.clone(), store.clone());
            thread::spawn(move || run_flusher(&sink, &signal, Flusher::new("s".into()), store))
        };
        put(&sink, key("a", 0.0));
        signal.wake();
        let t = Instant::now();
        while store.written.lock().is_empty() && t.elapsed() < FLUSH_INTERVAL {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(
            t.elapsed() < Duration::from_secs(1),
            "flush took {:?}",
            t.elapsed()
        );
        signal.stop();
        thread.join().unwrap();
    }

    #[test]
    fn signal_wait_reports_why_it_returned() {
        let s = Signal::default();
        assert_eq!(s.wait(Duration::from_millis(1)), Wake::Timeout);
        s.wake();
        assert_eq!(s.wait(Duration::from_secs(5)), Wake::Woken);
        assert_eq!(s.wait(Duration::from_millis(1)), Wake::Timeout);
        s.stop();
        assert_eq!(s.wait(Duration::from_secs(5)), Wake::Stop);
    }
}
