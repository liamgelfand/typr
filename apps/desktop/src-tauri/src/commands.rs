use crate::state::AppState;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use typr_analytics::ErrorProfile;
use typr_db::{queries, Correction, DrillCard};
use uuid::Uuid;

#[derive(Serialize)]
pub struct CaptureStatus {
    pub running: bool,
    pub paused: bool,
    pub events_buffered: usize,
    /// Why capture isn't receiving keys (e.g. missing macOS permission).
    pub error: Option<String>,
}

/// A single wrong keystroke captured during a typing run. `prev` is the
/// character correctly typed just before, so we can attribute the error to a
/// bigram.
#[derive(Deserialize)]
pub struct TypingMiss {
    pub prev: Option<String>,
    pub expected: String,
    pub typed: String,
    /// Position in the target. Several misses at one position are one error
    /// for that bigram.
    #[serde(default)]
    pub index: Option<usize>,
}

#[derive(Deserialize)]
pub struct TypingRun {
    pub kind: String,
    pub target: String,
    pub duration_ms: f64,
    pub keystrokes: i64,
    pub misses: Vec<TypingMiss>,
    /// Practice mode (e.g. "adaptive"), if the caller knows it.
    #[serde(default)]
    pub mode: Option<String>,
}

#[derive(Serialize)]
pub struct TypingStats {
    pub wpm: f64,
    pub accuracy: f64,
    pub errors: i64,
}

#[tauri::command]
pub fn get_onboarding_complete(state: State<'_, AppState>) -> Result<bool, String> {
    Ok(
        queries::get_setting(state.db.lock().conn(), "onboarding_complete")
            .map_err(|e| e.to_string())?
            .map(|v| v == "true")
            .unwrap_or(false),
    )
}

#[tauri::command]
pub fn set_onboarding_complete(state: State<'_, AppState>) -> Result<(), String> {
    let db = state.db.lock();
    queries::set_setting(db.conn(), "onboarding_complete", "true").map_err(|e| e.to_string())?;
    // Consent was just granted, so opt the user into passive capture by default.
    queries::set_setting(db.conn(), "capture_enabled", "true").map_err(|e| e.to_string())?;
    Ok(())
}

/// Start the passive capture pipeline if it isn't already running. Shared by
/// the `start_capture` command and the automatic start-on-launch path.
pub fn ensure_capture_started(state: &AppState) -> Result<(), String> {
    let mut guard = state.capture.lock();
    if guard.is_some() {
        return Ok(());
    }
    let blocklist = {
        let db = state.db.lock();
        queries::get_blocklist(db.conn()).map_err(|e| e.to_string())?
    };
    let session_id = Uuid::new_v4().to_string();
    let handle = typr_capture::CaptureHandle::start(
        typr_capture::CaptureConfig {
            db_path: state.db_path.clone(),
            session_id,
        },
        blocklist,
    )?;
    {
        let db = state.db.lock();
        queries::set_setting(db.conn(), "capture_enabled", "true").map_err(|e| e.to_string())?;
    }
    *guard = Some(handle);
    Ok(())
}

#[tauri::command]
pub fn start_capture(app: AppHandle, state: State<'_, AppState>) -> Result<CaptureStatus, String> {
    let started = ensure_capture_started(&state);
    crate::refresh_tray(&app);
    started?;
    let guard = state.capture.lock();
    Ok(capture_status_from_guard(&guard))
}

/// Stop capture and wait for its final flush. The handle is taken out of the
/// mutex first so status polls aren't blocked meanwhile.
fn stop_capture_handle(state: &AppState) {
    let handle = state.capture.lock().take();
    if let Some(mut handle) = handle {
        handle.stop();
    }
}

#[tauri::command]
pub fn stop_capture(app: AppHandle, state: State<'_, AppState>) -> Result<CaptureStatus, String> {
    stop_capture_handle(&state);
    crate::refresh_tray(&app);
    queries::set_setting(state.db.lock().conn(), "capture_enabled", "false")
        .map_err(|e| e.to_string())?;
    Ok(CaptureStatus {
        running: false,
        paused: false,
        events_buffered: 0,
        error: None,
    })
}

#[tauri::command]
pub fn toggle_pause_capture(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<CaptureStatus, String> {
    crate::toggle_pause(&app);
    let guard = state.capture.lock();
    Ok(capture_status_from_guard(&guard))
}

#[tauri::command]
pub fn get_capture_status(state: State<'_, AppState>) -> Result<CaptureStatus, String> {
    let guard = state.capture.lock();
    Ok(capture_status_from_guard(&guard))
}

fn capture_status_from_guard(
    guard: &parking_lot::MutexGuard<Option<typr_capture::CaptureHandle>>,
) -> CaptureStatus {
    if let Some(handle) = guard.as_ref() {
        let s = handle.state();
        CaptureStatus {
            running: s.running,
            paused: s.paused,
            events_buffered: s.events_buffered,
            error: s.error,
        }
    } else {
        CaptureStatus {
            running: false,
            paused: false,
            events_buffered: 0,
            error: None,
        }
    }
}

#[tauri::command]
pub fn get_error_profile(state: State<'_, AppState>) -> Result<ErrorProfile, String> {
    let weak =
        queries::get_top_weak_bigrams(state.db.lock().conn(), 20).map_err(|e| e.to_string())?;
    let slow = queries::get_slow_bigrams(state.db.lock().conn(), 20).map_err(|e| e.to_string())?;
    let substitutions =
        queries::get_substitution_pairs(state.db.lock().conn(), 20).map_err(|e| e.to_string())?;
    Ok(ErrorProfile::from_db_stats(weak, slow, substitutions))
}

#[tauri::command]
pub fn get_run_history(
    state: State<'_, AppState>,
    days: i64,
) -> Result<Vec<queries::RunRecord>, String> {
    queries::get_run_history(state.db.lock().conn(), days, chrono::Utc::now().timestamp())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_daily_summary(
    state: State<'_, AppState>,
    days: i64,
) -> Result<Vec<queries::DailySummary>, String> {
    queries::get_daily_summary(state.db.lock().conn(), days, chrono::Utc::now().timestamp())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_key_stats(state: State<'_, AppState>) -> Result<Vec<queries::KeyStat>, String> {
    queries::get_key_stats(state.db.lock().conn()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_sessions(state: State<'_, AppState>) -> Result<Vec<typr_db::SessionSummary>, String> {
    queries::get_recent_sessions(state.db.lock().conn(), 30).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_blocklist(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    queries::get_blocklist(state.db.lock().conn()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn add_blocklist_pattern(state: State<'_, AppState>, pattern: String) -> Result<(), String> {
    queries::add_blocklist_pattern(state.db.lock().conn(), &pattern).map_err(|e| e.to_string())?;
    if let Some(handle) = state.capture.lock().as_ref() {
        let list = queries::get_blocklist(state.db.lock().conn()).map_err(|e| e.to_string())?;
        handle.update_blocklist(list);
    }
    Ok(())
}

#[tauri::command]
pub fn remove_blocklist_pattern(state: State<'_, AppState>, pattern: String) -> Result<(), String> {
    queries::remove_blocklist_pattern(state.db.lock().conn(), &pattern)
        .map_err(|e| e.to_string())?;
    if let Some(handle) = state.capture.lock().as_ref() {
        let list = queries::get_blocklist(state.db.lock().conn()).map_err(|e| e.to_string())?;
        handle.update_blocklist(list);
    }
    Ok(())
}

#[tauri::command]
pub fn export_data(state: State<'_, AppState>) -> Result<String, String> {
    queries::export_all_json(state.db.lock().conn()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_all_data(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    stop_capture_handle(&state);
    crate::refresh_tray(&app);
    let db = state.db.lock();
    queries::delete_all_user_data(db.conn()).map_err(|e| e.to_string())?;
    // Capture was just stopped; record that so it doesn't silently restart on
    // next launch. The blocklist is intentionally kept.
    queries::set_setting(db.conn(), "capture_enabled", "false").map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_store_raw_events(state: State<'_, AppState>) -> Result<bool, String> {
    queries::store_raw_events_enabled(state.db.lock().conn()).map_err(|e| e.to_string())
}

/// Opt in/out of keeping the raw key event log. Opting out purges it now.
#[tauri::command]
pub fn set_store_raw_events(state: State<'_, AppState>, enabled: bool) -> Result<(), String> {
    let db = state.db.lock();
    queries::set_setting(
        db.conn(),
        queries::STORE_RAW_EVENTS,
        if enabled { "true" } else { "false" },
    )
    .map_err(|e| e.to_string())?;
    queries::purge_raw_events(db.conn()).map_err(|e| e.to_string())?;
    Ok(())
}

fn is_bigram_char(c: char) -> bool {
    c.is_alphanumeric()
}

/// Errors counted at most once per target position (misses without an index
/// each count). Used for display only; accuracy counts every wrong keystroke.
fn distinct_error_count(misses: &[TypingMiss]) -> i64 {
    let mut positions = std::collections::HashSet::new();
    misses
        .iter()
        .filter(|m| m.index.is_none_or(|i| positions.insert(i)))
        .count() as i64
}

/// The one definition of typing stats, shown in the UI after a run:
/// `wpm = chars / 5 / minutes`, `accuracy = correct keystrokes / keystrokes`
/// (as a percentage), where `wrong_keystrokes` is every wrong key pressed,
/// including repeats at the same position.
fn compute_stats(
    target_chars: usize,
    duration_ms: f64,
    keystrokes: i64,
    wrong_keystrokes: i64,
) -> (f64, f64) {
    let wpm = if duration_ms > 0.0 {
        (target_chars as f64 / 5.0) / (duration_ms / 60000.0)
    } else {
        0.0
    };
    let accuracy = if keystrokes > 0 {
        ((keystrokes - wrong_keystrokes).max(0) as f64 / keystrokes as f64) * 100.0
    } else {
        100.0
    };
    (wpm, accuracy)
}

/// Persist a completed typing run (practice or drill). The frontend validates
/// every keystroke, so we receive the exact set of wrong keystrokes and the
/// true elapsed time rather than re-deriving them from a final string.
#[tauri::command]
pub fn record_typing(
    state: State<'_, AppState>,
    mut run: TypingRun,
) -> Result<TypingStats, String> {
    if run.target.is_empty() || run.keystrokes <= 0 {
        return Err("nothing to record: empty run".into());
    }
    if !run.duration_ms.is_finite() || run.duration_ms < 0.0 {
        run.duration_ms = 0.0;
    }
    let session_kind = if run.kind == "drill" {
        "drill"
    } else {
        "practice"
    };
    let session_id = Uuid::new_v4().to_string();
    let errors = distinct_error_count(&run.misses);
    let (wpm, accuracy) = compute_stats(
        run.target.chars().count(),
        run.duration_ms,
        run.keystrokes,
        run.misses.len() as i64,
    );

    {
        let db = state.db.lock();
        let conn = db.conn();
        queries::create_session(conn, &session_id, session_kind).map_err(|e| e.to_string())?;

        // Every adjacent letter/number pair the user got through counts as a
        // bigram attempt, so error rates are meaningful (not always ~100%).
        let chars: Vec<char> = run.target.chars().collect();
        for w in chars.windows(2) {
            if is_bigram_char(w[0]) && is_bigram_char(w[1]) {
                let bigram = format!("{}{}", w[0], w[1]);
                queries::upsert_bigram_stat(conn, &bigram, 0, 1, None)
                    .map_err(|e| e.to_string())?;
            }
        }

        // Every miss is kept as a correction, but a bigram gets at most one
        // error per target position (it was only attempted once there).
        let mut errored_positions = std::collections::HashSet::new();
        for m in &run.misses {
            let intended_bigram = m.prev.as_ref().map(|p| format!("{}{}", p, m.expected));
            let typed_bigram = format!("{}{}", m.prev.clone().unwrap_or_default(), m.typed);
            queries::insert_correction(
                conn,
                &Correction {
                    session_id: session_id.clone(),
                    typed_bigram,
                    intended_bigram: intended_bigram.clone(),
                    confidence: 1.0,
                    source: session_kind.to_string(),
                },
            )
            .map_err(|e| e.to_string())?;
            let first_at_position = m.index.is_none_or(|i| errored_positions.insert(i));
            if let Some(intended) = intended_bigram.filter(|_| first_at_position) {
                queries::upsert_bigram_stat(conn, &intended, 1, 0, None)
                    .map_err(|e| e.to_string())?;
            }
        }

        // Backdate the start so the session spans the time actually spent
        // typing; the daily goal sums these durations.
        queries::insert_run(
            conn,
            &queries::RunRecord {
                session_id: session_id.clone(),
                kind: session_kind.to_string(),
                started_at: chrono::Utc::now().timestamp() - (run.duration_ms / 1000.0) as i64,
                wpm,
                accuracy,
                errors,
                keystrokes: run.keystrokes,
                duration_ms: run.duration_ms,
                mode: run.mode.clone(),
            },
        )
        .map_err(|e| e.to_string())?;

        let secs = (run.duration_ms / 1000.0).clamp(0.0, 3600.0) as i64;
        queries::end_session_after(conn, &session_id, secs).map_err(|e| e.to_string())?;
    }

    Ok(TypingStats {
        wpm,
        accuracy,
        errors,
    })
}

/// Settings the UI may read/write through `get_setting`/`set_setting`.
const UI_SETTINGS: &[&str] = &[queries::DAILY_GOAL_MINUTES];

fn check_ui_setting(key: &str) -> Result<(), String> {
    if UI_SETTINGS.contains(&key) {
        Ok(())
    } else {
        Err(format!("setting not accessible: {key}"))
    }
}

#[tauri::command]
pub fn get_setting(state: State<'_, AppState>, key: String) -> Result<Option<String>, String> {
    check_ui_setting(&key)?;
    queries::get_setting(state.db.lock().conn(), &key).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_setting(state: State<'_, AppState>, key: String, value: String) -> Result<(), String> {
    check_ui_setting(&key)?;
    if key == queries::DAILY_GOAL_MINUTES {
        match value.parse::<i64>() {
            Ok(m) if (1..=600).contains(&m) => {}
            _ => return Err("daily goal must be 1-600 minutes".into()),
        }
    }
    queries::set_setting(state.db.lock().conn(), &key, &value).map_err(|e| e.to_string())
}

/// Practiced minutes today plus current/best streak (local days).
#[tauri::command]
pub fn get_daily_progress(state: State<'_, AppState>) -> Result<queries::DailyProgress, String> {
    use chrono::Offset;
    let now = chrono::Local::now();
    let offset = now.offset().fix().local_minus_utc() as i64;
    queries::get_daily_progress(state.db.lock().conn(), now.timestamp(), offset)
        .map_err(|e| e.to_string())
}

/// One table as CSV: "bigram_stats", "corrections" or "sessions".
#[tauri::command]
pub fn export_csv(state: State<'_, AppState>, kind: String) -> Result<String, String> {
    queries::export_csv(state.db.lock().conn(), &kind).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_due_drills(state: State<'_, AppState>) -> Result<Vec<DrillCard>, String> {
    let now = chrono::Utc::now().timestamp();
    queries::get_due_drill_cards(state.db.lock().conn(), now).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_all_drill_cards(state: State<'_, AppState>) -> Result<Vec<DrillCard>, String> {
    queries::get_all_drill_cards(state.db.lock().conn()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn save_drill_cards(state: State<'_, AppState>, cards: Vec<DrillCard>) -> Result<(), String> {
    for card in cards {
        queries::upsert_drill_card(state.db.lock().conn(), &card).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn get_event_count(state: State<'_, AppState>) -> Result<i64, String> {
    queries::event_count(state.db.lock().conn()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn miss(index: Option<usize>) -> TypingMiss {
        TypingMiss {
            prev: None,
            expected: "a".into(),
            typed: "b".into(),
            index,
        }
    }

    #[test]
    fn errors_dedupe_by_position() {
        let m = [
            miss(Some(1)),
            miss(Some(1)),
            miss(Some(2)),
            miss(None),
            miss(None),
        ];
        assert_eq!(distinct_error_count(&m), 4);
    }

    #[test]
    fn only_whitelisted_settings_are_accessible() {
        assert!(check_ui_setting("daily_goal_minutes").is_ok());
        assert!(check_ui_setting("title_hash_salt").is_err());
        assert!(check_ui_setting("capture_enabled").is_err());
    }

    #[test]
    fn stats_formula() {
        let (wpm, acc) = compute_stats(50, 60_000.0, 52, 2);
        assert!((wpm - 10.0).abs() < 1e-9);
        assert!((acc - 50.0 / 52.0 * 100.0).abs() < 1e-9);
        // 3 wrong keys at one position still cost 3 keystrokes of accuracy.
        let (_, acc) = compute_stats(7, 1000.0, 10, 3);
        assert!((acc - 70.0).abs() < 1e-9);
        assert_eq!(compute_stats(5, 0.0, 0, 0), (0.0, 100.0));
    }
}
