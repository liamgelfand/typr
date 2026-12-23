use crate::DbError;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyEvent {
    pub session_id: String,
    pub key_code: String,
    pub event_type: String,
    pub ts_monotonic: f64,
    pub app_bundle: Option<String>,
    pub window_title_hash: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Correction {
    pub session_id: String,
    pub typed_bigram: String,
    pub intended_bigram: Option<String>,
    pub confidence: f64,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BigramStat {
    pub bigram: String,
    pub error_count: i64,
    pub attempt_count: i64,
    pub delay_p50_ms: Option<f64>,
    pub delay_p95_ms: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubstitutionPair {
    pub typed: String,
    pub intended: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DrillCard {
    pub id: String,
    pub prompt: String,
    pub target_keys: String,
    pub ease: f64,
    pub interval_days: i64,
    pub repetitions: i64,
    pub due_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSummary {
    pub id: String,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub session_type: String,
    pub event_count: i64,
}

pub const STORE_RAW_EVENTS: &str = "store_raw_events";
pub const RAW_EVENTS_RETENTION_DAYS: &str = "raw_events_retention_days";
pub const DEFAULT_RAW_EVENTS_RETENTION_DAYS: i64 = 7;
pub const TITLE_HASH_SALT: &str = "title_hash_salt";

pub fn create_session(conn: &Connection, id: &str, session_type: &str) -> Result<(), DbError> {
    let now = chrono::Utc::now().timestamp();
    conn.execute(
        "INSERT INTO sessions (id, started_at, session_type) VALUES (?1, ?2, ?3)",
        params![id, now, session_type],
    )?;
    Ok(())
}

pub fn end_session(conn: &Connection, id: &str) -> Result<(), DbError> {
    let now = chrono::Utc::now().timestamp();
    conn.execute(
        "UPDATE sessions SET ended_at = ?1 WHERE id = ?2",
        params![now, id],
    )?;
    Ok(())
}

/// Like `end_session`, but backdates `started_at` so the session spans the
/// real time spent typing (`duration_secs`). Practice sessions are recorded
/// only once finished, so this is what makes practiced minutes meaningful.
pub fn end_session_after(conn: &Connection, id: &str, duration_secs: i64) -> Result<(), DbError> {
    let now = chrono::Utc::now().timestamp();
    conn.execute(
        "UPDATE sessions SET ended_at = ?1, started_at = ?1 - ?2 WHERE id = ?3",
        params![now, duration_secs.max(0), id],
    )?;
    Ok(())
}

pub fn insert_events_batch(conn: &Connection, events: &[KeyEvent]) -> Result<(), DbError> {
    if events.is_empty() {
        return Ok(());
    }
    // Join the caller's transaction if there is one (SQLite can't nest BEGIN).
    let tx = if conn.is_autocommit() {
        Some(conn.unchecked_transaction()?)
    } else {
        None
    };
    {
        let mut stmt = conn.prepare(
            "INSERT INTO events (session_id, key_code, event_type, ts_monotonic, app_bundle, window_title_hash)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        for e in events {
            stmt.execute(params![
                e.session_id,
                e.key_code,
                e.event_type,
                e.ts_monotonic,
                e.app_bundle,
                e.window_title_hash,
            ])?;
        }
    }
    if let Some(tx) = tx {
        tx.commit()?;
    }
    Ok(())
}

pub fn insert_correction(conn: &Connection, c: &Correction) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO corrections (session_id, typed_bigram, intended_bigram, confidence, source)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            c.session_id,
            c.typed_bigram,
            c.intended_bigram,
            c.confidence,
            c.source
        ],
    )?;
    Ok(())
}

/// Recent delay samples kept per bigram for the p50/p95 estimate.
pub const DELAY_SAMPLES_PER_BIGRAM: i64 = 50;
/// Bigrams with fewer attempts than this are too noisy to rank as weak.
pub const WEAK_MIN_ATTEMPTS: i64 = 5;
/// Additive smoothing for weak-bigram ranking: one pseudo-error over ten
/// pseudo-attempts, so 1/1 doesn't outrank 30/100.
pub const SMOOTHING_ERRORS: f64 = 1.0;
pub const SMOOTHING_ATTEMPTS: f64 = 10.0;

/// Error rate shrunk towards a 10% prior; what weak bigrams are ranked by.
pub fn smoothed_error_rate(error_count: i64, attempt_count: i64) -> f64 {
    (error_count as f64 + SMOOTHING_ERRORS) / (attempt_count as f64 + SMOOTHING_ATTEMPTS)
}

/// Linearly interpolated percentile (`p` in 0..=1) of already-sorted samples.
pub fn percentile(sorted: &[f64], p: f64) -> Option<f64> {
    let last = sorted.len().checked_sub(1)?;
    let rank = p.clamp(0.0, 1.0) * last as f64;
    let lo = rank.floor() as usize;
    let hi = rank.ceil() as usize;
    Some(sorted[lo] + (sorted[hi] - sorted[lo]) * (rank - lo as f64))
}

/// Add to a bigram's counts and, if given, record one inter-key delay sample.
/// `error_count` never exceeds `attempt_count`.
pub fn upsert_bigram_stat(
    conn: &Connection,
    bigram: &str,
    error_delta: i64,
    attempt_delta: i64,
    delay_ms: Option<f64>,
) -> Result<(), DbError> {
    let now = chrono::Utc::now().timestamp();
    conn.execute(
        "INSERT INTO bigram_stats (bigram, error_count, attempt_count, updated_at)
         VALUES (?1, MIN(?2, MAX(?3, 0)), ?3, ?4)
         ON CONFLICT(bigram) DO UPDATE SET
           error_count = MIN(error_count + ?2, attempt_count + excluded.attempt_count),
           attempt_count = attempt_count + excluded.attempt_count,
           updated_at = excluded.updated_at",
        params![bigram, error_delta.max(0), attempt_delta, now],
    )?;
    if let Some(d) = delay_ms.filter(|d| d.is_finite()) {
        record_bigram_delay(conn, bigram, d)?;
    }
    Ok(())
}

/// Store a delay sample, keep only the most recent ones for the bigram, and
/// refresh its p50/p95 from what's left.
fn record_bigram_delay(conn: &Connection, bigram: &str, delay_ms: f64) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO bigram_delay_samples (bigram, delay_ms) VALUES (?1, ?2)",
        params![bigram, delay_ms],
    )?;
    conn.execute(
        "DELETE FROM bigram_delay_samples
         WHERE bigram = ?1 AND id NOT IN (
           SELECT id FROM bigram_delay_samples WHERE bigram = ?1 ORDER BY id DESC LIMIT ?2
         )",
        params![bigram, DELAY_SAMPLES_PER_BIGRAM],
    )?;
    let mut samples = {
        let mut stmt =
            conn.prepare("SELECT delay_ms FROM bigram_delay_samples WHERE bigram = ?1")?;
        let rows = stmt.query_map([bigram], |r| r.get::<_, f64>(0))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    samples.sort_by(f64::total_cmp);
    conn.execute(
        "UPDATE bigram_stats SET delay_p50_ms = ?2, delay_p95_ms = ?3 WHERE bigram = ?1",
        params![
            bigram,
            percentile(&samples, 0.5),
            percentile(&samples, 0.95)
        ],
    )?;
    Ok(())
}

/// Bigrams ranked by smoothed error rate, ignoring ones with too few attempts.
pub fn get_top_weak_bigrams(conn: &Connection, limit: i64) -> Result<Vec<BigramStat>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT bigram, error_count, attempt_count, delay_p50_ms, delay_p95_ms
         FROM bigram_stats
         WHERE attempt_count >= ?2
         ORDER BY (error_count + ?3) / (attempt_count + ?4) DESC, error_count DESC, bigram
         LIMIT ?1",
    )?;
    let rows = stmt.query_map(
        params![
            limit,
            WEAK_MIN_ATTEMPTS,
            SMOOTHING_ERRORS,
            SMOOTHING_ATTEMPTS
        ],
        |row| {
            Ok(BigramStat {
                bigram: row.get(0)?,
                error_count: row.get(1)?,
                attempt_count: row.get(2)?,
                delay_p50_ms: row.get(3)?,
                delay_p95_ms: row.get(4)?,
            })
        },
    )?;
    rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)
}

pub fn get_slow_bigrams(conn: &Connection, limit: i64) -> Result<Vec<BigramStat>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT bigram, error_count, attempt_count, delay_p50_ms, delay_p95_ms
         FROM bigram_stats
         WHERE delay_p50_ms IS NOT NULL
         ORDER BY delay_p50_ms DESC
         LIMIT ?1",
    )?;
    let rows = stmt.query_map([limit], |row| {
        Ok(BigramStat {
            bigram: row.get(0)?,
            error_count: row.get(1)?,
            attempt_count: row.get(2)?,
            delay_p50_ms: row.get(3)?,
            delay_p95_ms: row.get(4)?,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)
}

/// Most frequent typed -> intended bigram substitutions across corrections.
pub fn get_substitution_pairs(
    conn: &Connection,
    limit: i64,
) -> Result<Vec<SubstitutionPair>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT typed_bigram, intended_bigram, COUNT(*) AS n
         FROM corrections
         WHERE intended_bigram IS NOT NULL AND typed_bigram <> intended_bigram
         GROUP BY typed_bigram, intended_bigram
         ORDER BY n DESC, intended_bigram, typed_bigram
         LIMIT ?1",
    )?;
    let rows = stmt.query_map([limit], |row| {
        Ok(SubstitutionPair {
            typed: row.get(0)?,
            intended: row.get(1)?,
            count: row.get(2)?,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)
}

pub fn get_setting(conn: &Connection, key: &str) -> Result<Option<String>, DbError> {
    let mut stmt = conn.prepare("SELECT value FROM settings WHERE key = ?1")?;
    let mut rows = stmt.query([key])?;
    if let Some(row) = rows.next()? {
        Ok(Some(row.get(0)?))
    } else {
        Ok(None)
    }
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub fn get_blocklist(conn: &Connection) -> Result<Vec<String>, DbError> {
    let mut stmt = conn.prepare("SELECT pattern FROM app_blocklist")?;
    let rows = stmt.query_map([], |row| row.get(0))?;
    rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)
}

pub fn add_blocklist_pattern(conn: &Connection, pattern: &str) -> Result<(), DbError> {
    conn.execute(
        "INSERT OR IGNORE INTO app_blocklist (pattern) VALUES (?1)",
        [pattern],
    )?;
    Ok(())
}

pub fn remove_blocklist_pattern(conn: &Connection, pattern: &str) -> Result<(), DbError> {
    conn.execute("DELETE FROM app_blocklist WHERE pattern = ?1", [pattern])?;
    Ok(())
}

/// Add `n` captured keystrokes to a session's aggregate count.
pub fn add_session_key_count(conn: &Connection, session_id: &str, n: i64) -> Result<(), DbError> {
    conn.execute(
        "UPDATE sessions SET key_count = key_count + ?1 WHERE id = ?2",
        params![n, session_id],
    )?;
    Ok(())
}

/// Whether the user opted in to keeping the raw, ordered key event log.
pub fn store_raw_events_enabled(conn: &Connection) -> Result<bool, DbError> {
    Ok(get_setting(conn, STORE_RAW_EVENTS)?.as_deref() == Some("true"))
}

/// Enforce the raw event retention policy. With `store_raw_events` off, every
/// raw event is deleted; otherwise events older than
/// `raw_events_retention_days` (default 7) are. Returns rows deleted.
pub fn purge_raw_events(conn: &Connection) -> Result<usize, DbError> {
    if !store_raw_events_enabled(conn)? {
        return Ok(conn.execute("DELETE FROM events", [])?);
    }
    let days = get_setting(conn, RAW_EVENTS_RETENTION_DAYS)?
        .and_then(|v| v.parse::<i64>().ok())
        .filter(|d| *d >= 0)
        .unwrap_or(DEFAULT_RAW_EVENTS_RETENTION_DAYS);
    let cutoff = chrono::Utc::now().timestamp() - days * 86_400;
    Ok(conn.execute("DELETE FROM events WHERE created_at < ?1", [cutoff])?)
}

/// The per-install salt for window-title hashes, created if missing.
pub fn get_or_create_title_hash_salt(conn: &Connection) -> Result<String, DbError> {
    conn.execute(
        "INSERT OR IGNORE INTO settings (key, value) VALUES (?1, lower(hex(randomblob(16))))",
        [TITLE_HASH_SALT],
    )?;
    Ok(get_setting(conn, TITLE_HASH_SALT)?.unwrap_or_default())
}

pub fn get_recent_sessions(conn: &Connection, limit: i64) -> Result<Vec<SessionSummary>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT s.id, s.started_at, s.ended_at, s.session_type, s.key_count
         FROM sessions s
         ORDER BY s.started_at DESC
         LIMIT ?1",
    )?;
    let rows = stmt.query_map([limit], |row| {
        Ok(SessionSummary {
            id: row.get(0)?,
            started_at: row.get(1)?,
            ended_at: row.get(2)?,
            session_type: row.get(3)?,
            event_count: row.get(4)?,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)
}

pub fn upsert_drill_card(conn: &Connection, card: &DrillCard) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO drill_cards (id, prompt, target_keys, ease, interval_days, repetitions, due_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(id) DO UPDATE SET
           prompt = excluded.prompt,
           target_keys = excluded.target_keys,
           ease = excluded.ease,
           interval_days = excluded.interval_days,
           repetitions = excluded.repetitions,
           due_at = excluded.due_at",
        params![
            card.id,
            card.prompt,
            card.target_keys,
            card.ease,
            card.interval_days,
            card.repetitions,
            card.due_at
        ],
    )?;
    Ok(())
}

fn map_drill_card(row: &rusqlite::Row<'_>) -> rusqlite::Result<DrillCard> {
    Ok(DrillCard {
        id: row.get(0)?,
        prompt: row.get(1)?,
        target_keys: row.get(2)?,
        ease: row.get(3)?,
        interval_days: row.get(4)?,
        repetitions: row.get(5)?,
        due_at: row.get(6)?,
    })
}

pub fn get_due_drill_cards(conn: &Connection, now: i64) -> Result<Vec<DrillCard>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT id, prompt, target_keys, ease, interval_days, repetitions, due_at
         FROM drill_cards WHERE due_at <= ?1 ORDER BY due_at ASC",
    )?;
    let rows = stmt.query_map([now], map_drill_card)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)
}

pub fn get_all_drill_cards(conn: &Connection) -> Result<Vec<DrillCard>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT id, prompt, target_keys, ease, interval_days, repetitions, due_at
         FROM drill_cards ORDER BY due_at ASC",
    )?;
    let rows = stmt.query_map([], map_drill_card)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)
}

/// Run `sql` and turn each row into a JSON object keyed by column name.
fn query_json_rows(conn: &Connection, sql: &str) -> Result<Vec<serde_json::Value>, DbError> {
    use rusqlite::types::ValueRef;
    let mut stmt = conn.prepare(sql)?;
    let names: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
    let rows = stmt.query_map([], |row| {
        let mut obj = serde_json::Map::new();
        for (i, name) in names.iter().enumerate() {
            let v = match row.get_ref(i)? {
                ValueRef::Null => serde_json::Value::Null,
                ValueRef::Integer(n) => n.into(),
                ValueRef::Real(f) => f.into(),
                ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned().into(),
                ValueRef::Blob(b) => b
                    .iter()
                    .map(|x| format!("{x:02x}"))
                    .collect::<String>()
                    .into(),
            };
            obj.insert(name.clone(), v);
        }
        Ok(serde_json::Value::Object(obj))
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)
}

/// Everything Typr has learned, as JSON. Raw key events are deliberately not
/// included, and neither is the title-hash salt.
pub fn export_all_json(conn: &Connection) -> Result<String, DbError> {
    let bigram_stats = query_json_rows(
        conn,
        "SELECT bigram, error_count, attempt_count, delay_p50_ms, delay_p95_ms, updated_at
         FROM bigram_stats ORDER BY bigram",
    )?;
    let bigram_delay_samples = query_json_rows(
        conn,
        "SELECT bigram, delay_ms FROM bigram_delay_samples ORDER BY bigram, id",
    )?;
    let corrections = query_json_rows(
        conn,
        "SELECT id, session_id, typed_bigram, intended_bigram, confidence, source, created_at
         FROM corrections ORDER BY id",
    )?;
    let drill_cards = query_json_rows(
        conn,
        "SELECT id, prompt, target_keys, ease, interval_days, repetitions, due_at, created_at
         FROM drill_cards ORDER BY due_at",
    )?;
    let sessions = query_json_rows(
        conn,
        "SELECT id, started_at, ended_at, session_type, key_count
         FROM sessions ORDER BY started_at",
    )?;
    let runs = query_json_rows(
        conn,
        "SELECT id, session_id, kind, started_at, wpm, accuracy, errors, keystrokes, duration_ms, mode
         FROM runs ORDER BY id",
    )?;
    let blocklist = get_blocklist(conn)?;
    let mut settings = serde_json::Map::new();
    {
        let mut stmt =
            conn.prepare("SELECT key, value FROM settings WHERE key <> ?1 ORDER BY key")?;
        let rows = stmt.query_map([TITLE_HASH_SALT], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for r in rows {
            let (k, v) = r?;
            settings.insert(k, v.into());
        }
    }
    let export = serde_json::json!({
        "bigram_stats": bigram_stats,
        "bigram_delay_samples": bigram_delay_samples,
        "corrections": corrections,
        "drill_cards": drill_cards,
        "sessions": sessions,
        "runs": runs,
        "blocklist": blocklist,
        "settings": settings,
        "exported_at": chrono::Utc::now().timestamp(),
    });
    Ok(serde_json::to_string_pretty(&export)?)
}

pub const DAILY_GOAL_MINUTES: &str = "daily_goal_minutes";
pub const DEFAULT_DAILY_GOAL_MINUTES: i64 = 10;
const SECS_PER_DAY: i64 = 86_400;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DailyProgress {
    pub goal_minutes: i64,
    pub today_minutes: f64,
    pub current_streak: i64,
    pub best_streak: i64,
}

/// Current and best run of consecutive days. `days` are day numbers (any
/// order, duplicates allowed). The current streak is still alive if the most
/// recent practice day is yesterday, so it doesn't reset until a day is missed.
pub fn compute_streaks(days: &[i64], today: i64) -> (i64, i64) {
    // Days after `today` (clock or timezone changes) can't extend the current streak.
    let mut d: Vec<i64> = days.iter().copied().filter(|&x| x <= today).collect();
    d.sort_unstable();
    d.dedup();
    let mut best = 0;
    let mut run = 0;
    let mut prev: Option<i64> = None;
    for &day in &d {
        run = if prev == Some(day - 1) { run + 1 } else { 1 };
        best = best.max(run);
        prev = Some(day);
    }
    let current = match prev {
        Some(last) if last >= today - 1 => {
            // `run` is the streak ending at the last practice day.
            run
        }
        _ => 0,
    };
    (current, best)
}

/// Practiced minutes today plus streaks, from practice/drill sessions only
/// (passive capture sessions don't count). Days are local days, via
/// `tz_offset_secs` (seconds east of UTC).
pub fn get_daily_progress(
    conn: &Connection,
    now: i64,
    tz_offset_secs: i64,
) -> Result<DailyProgress, DbError> {
    let goal_minutes = get_setting(conn, DAILY_GOAL_MINUTES)?
        .and_then(|v| v.parse::<i64>().ok())
        .filter(|g| *g > 0)
        .unwrap_or(DEFAULT_DAILY_GOAL_MINUTES);
    let today = (now + tz_offset_secs).div_euclid(SECS_PER_DAY);

    let mut stmt = conn.prepare(
        "SELECT (started_at + ?1) / 86400 - ((started_at + ?1) % 86400 < 0) AS day,
                SUM(MAX(COALESCE(ended_at, started_at) - started_at, 0))
         FROM sessions
         WHERE session_type IN ('practice', 'drill')
         GROUP BY day",
    )?;
    let rows = stmt.query_map([tz_offset_secs], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
    })?;
    let mut days = Vec::new();
    let mut today_secs = 0;
    for r in rows {
        let (day, secs) = r?;
        if day == today {
            today_secs = secs;
        }
        days.push(day);
    }
    let (current_streak, best_streak) = compute_streaks(&days, today);
    Ok(DailyProgress {
        goal_minutes,
        today_minutes: today_secs as f64 / 60.0,
        current_streak,
        best_streak,
    })
}

/// Quote one CSV field (RFC 4180): wrap in quotes and double embedded quotes
/// when it contains a comma, quote, or line break. Fields starting with
/// `= + - @` (or tab/CR) get a leading `'` so spreadsheets don't run them as
/// formulas (typed bigrams like `=a` are plausible here).
pub fn csv_escape(field: &str) -> String {
    let mut f = std::borrow::Cow::Borrowed(field);
    if field.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        f = format!("'{field}").into();
    }
    if f.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", f.replace('"', "\"\""))
    } else {
        f.into_owned()
    }
}

fn csv_value(v: rusqlite::types::ValueRef<'_>) -> String {
    use rusqlite::types::ValueRef;
    match v {
        ValueRef::Null => String::new(),
        ValueRef::Integer(i) => i.to_string(),
        ValueRef::Real(f) => f.to_string(),
        ValueRef::Text(t) => csv_escape(&String::from_utf8_lossy(t)),
        ValueRef::Blob(_) => String::new(),
    }
}

/// Which table to export as CSV.
pub fn export_csv(conn: &Connection, kind: &str) -> Result<String, DbError> {
    let (header, sql) = match kind {
        "bigram_stats" => (
            "bigram,error_count,attempt_count,delay_p50_ms,delay_p95_ms,updated_at",
            "SELECT bigram, error_count, attempt_count, delay_p50_ms, delay_p95_ms, updated_at
             FROM bigram_stats ORDER BY bigram",
        ),
        "corrections" => (
            "id,session_id,typed_bigram,intended_bigram,confidence,source,created_at",
            "SELECT id, session_id, typed_bigram, intended_bigram, confidence, source, created_at
             FROM corrections ORDER BY id",
        ),
        "sessions" => (
            "id,started_at,ended_at,session_type,key_count",
            "SELECT id, started_at, ended_at, session_type, key_count
             FROM sessions ORDER BY started_at",
        ),
        other => return Err(DbError::Other(format!("unknown CSV export: {other}"))),
    };
    let mut out = String::from(header);
    out.push('\n');
    let mut stmt = conn.prepare(sql)?;
    let cols = stmt.column_count();
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let fields: Vec<String> = (0..cols)
            .map(|i| row.get_ref(i).map(csv_value))
            .collect::<Result<_, _>>()?;
        out.push_str(&fields.join(","));
        out.push('\n');
    }
    Ok(out)
}

pub fn delete_all_user_data(conn: &Connection) -> Result<(), DbError> {
    conn.execute_batch(
        "DELETE FROM events;
         DELETE FROM corrections;
         DELETE FROM bigram_stats;
         DELETE FROM bigram_delay_samples;
         DELETE FROM drill_cards;
         DELETE FROM runs;
         DELETE FROM sessions;
         VACUUM;",
    )?;
    Ok(())
}

/// Total captured keystrokes, from per-session aggregates (raw events are not
/// kept by default).
pub fn event_count(conn: &Connection) -> Result<i64, DbError> {
    let count: i64 = conn.query_row(
        "SELECT COALESCE(SUM(key_count), 0) FROM sessions",
        [],
        |r| r.get(0),
    )?;
    Ok(count)
}

/// One completed practice/drill round.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunRecord {
    pub session_id: String,
    pub kind: String,
    pub started_at: i64,
    pub wpm: f64,
    pub accuracy: f64,
    pub errors: i64,
    pub keystrokes: i64,
    pub duration_ms: f64,
    pub mode: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DailySummary {
    pub date: String,
    pub avg_wpm: f64,
    pub avg_accuracy: f64,
    pub runs: i64,
    pub minutes: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyStat {
    pub key: String,
    pub attempts: i64,
    pub errors: i64,
    pub avg_delay_ms: Option<f64>,
}

pub fn insert_run(conn: &Connection, r: &RunRecord) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO runs (session_id, kind, started_at, wpm, accuracy, errors, keystrokes, duration_ms, mode)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            r.session_id,
            r.kind,
            r.started_at,
            r.wpm,
            r.accuracy,
            r.errors,
            r.keystrokes,
            r.duration_ms,
            r.mode
        ],
    )?;
    Ok(())
}

/// Longest look-back window accepted by the stats queries (10 years).
pub const MAX_RANGE_DAYS: i64 = 3_650;

/// Start of a `days`-day window ending at `now`, with `days` clamped so a huge
/// value can't overflow.
fn window_start(days: i64, now: i64) -> i64 {
    now.saturating_sub(days.clamp(0, MAX_RANGE_DAYS) * 86_400)
}

/// Runs from the last `days` days (relative to `now`), oldest first.
pub fn get_run_history(conn: &Connection, days: i64, now: i64) -> Result<Vec<RunRecord>, DbError> {
    let since = window_start(days, now);
    let mut stmt = conn.prepare(
        "SELECT session_id, kind, started_at, wpm, accuracy, errors, keystrokes, duration_ms, mode
         FROM runs WHERE started_at >= ?1 ORDER BY started_at, id",
    )?;
    let rows = stmt.query_map([since], |row| {
        Ok(RunRecord {
            session_id: row.get(0)?,
            kind: row.get(1)?,
            started_at: row.get(2)?,
            wpm: row.get(3)?,
            accuracy: row.get(4)?,
            errors: row.get(5)?,
            keystrokes: row.get(6)?,
            duration_ms: row.get(7)?,
            mode: row.get(8)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Per-local-day averages over the last `days` days, oldest first.
pub fn get_daily_summary(
    conn: &Connection,
    days: i64,
    now: i64,
) -> Result<Vec<DailySummary>, DbError> {
    let since = window_start(days, now);
    let mut stmt = conn.prepare(
        "SELECT date(started_at, 'unixepoch', 'localtime') AS d,
                AVG(wpm), AVG(accuracy), COUNT(*), SUM(duration_ms) / 60000.0
         FROM runs WHERE started_at >= ?1 GROUP BY d ORDER BY d",
    )?;
    let rows = stmt.query_map([since], |row| {
        Ok(DailySummary {
            date: row.get(0)?,
            avg_wpm: row.get(1)?,
            avg_accuracy: row.get(2)?,
            runs: row.get(3)?,
            minutes: row.get(4)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Per-character stats derived from bigram stats: a bigram's attempts, errors
/// and delay are attributed to its second character (the key being pressed).
/// Delay is the attempt-weighted mean of the bigram p50s. Keys are folded to
/// lower case so shifted and unshifted presses of a letter count together.
pub fn get_key_stats(conn: &Connection) -> Result<Vec<KeyStat>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT lower(substr(bigram, 2, 1)) AS k,
                SUM(attempt_count), SUM(error_count),
                SUM(delay_p50_ms * attempt_count)
                    / NULLIF(SUM(CASE WHEN delay_p50_ms IS NOT NULL THEN attempt_count END), 0)
         FROM bigram_stats WHERE length(bigram) = 2
         GROUP BY k ORDER BY k",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(KeyStat {
            key: row.get(0)?,
            attempts: row.get(1)?,
            errors: row.get(2)?,
            avg_delay_ms: row.get(3)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Database;

    fn open() -> (tempdir::Dir, Database) {
        let dir = tempdir::Dir::new();
        let db = Database::open(dir.path().join("t.db")).unwrap();
        (dir, db)
    }

    /// Minimal self-cleaning temp dir (avoids a dev-dependency).
    mod tempdir {
        use std::path::{Path, PathBuf};
        use std::sync::atomic::{AtomicUsize, Ordering};

        pub struct Dir(PathBuf);
        impl Dir {
            pub fn new() -> Self {
                static N: AtomicUsize = AtomicUsize::new(0);
                let p = std::env::temp_dir().join(format!(
                    "typr-db-test-{}-{}",
                    std::process::id(),
                    N.fetch_add(1, Ordering::SeqCst)
                ));
                std::fs::create_dir_all(&p).unwrap();
                Self(p)
            }
            pub fn path(&self) -> &Path {
                &self.0
            }
        }
        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }

    fn event(session_id: &str) -> KeyEvent {
        KeyEvent {
            session_id: session_id.into(),
            key_code: "a".into(),
            event_type: "press".into(),
            ts_monotonic: 0.0,
            app_bundle: None,
            window_title_hash: None,
        }
    }

    #[test]
    fn fresh_db_defaults() {
        let (_d, db) = open();
        let c = db.conn();
        assert_eq!(
            get_setting(c, STORE_RAW_EVENTS).unwrap().as_deref(),
            Some("false")
        );
        assert_eq!(
            get_setting(c, RAW_EVENTS_RETENTION_DAYS)
                .unwrap()
                .as_deref(),
            Some("7")
        );
        let salt = get_setting(c, TITLE_HASH_SALT).unwrap().unwrap();
        assert_eq!(salt.len(), 32);
        assert_eq!(get_or_create_title_hash_salt(c).unwrap(), salt);
    }

    #[test]
    fn migration_002_purges_existing_events_once_and_backfills_counts() {
        let dir = tempdir::Dir::new();
        let path = dir.path().join("t.db");
        {
            // Simulate a pre-002 database.
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(include_str!("../migrations/001_initial.sql"))
                .unwrap();
            conn.execute_batch(
                "CREATE TABLE _migrations (version INTEGER PRIMARY KEY, applied_at INTEGER NOT NULL DEFAULT 0);
                 INSERT INTO _migrations (version) VALUES (1);",
            )
            .unwrap();
            create_session(&conn, "s1", "passive").unwrap();
            insert_events_batch(&conn, &[event("s1"), event("s1"), event("s1")]).unwrap();
        }
        let db = Database::open(&path).unwrap();
        assert_eq!(
            db.conn()
                .query_row("SELECT COUNT(*) FROM events", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert_eq!(event_count(db.conn()).unwrap(), 3);
        assert_eq!(
            get_recent_sessions(db.conn(), 10).unwrap()[0].event_count,
            3
        );

        // Re-opening must not run 002 again (opted-in raw events survive).
        set_setting(db.conn(), STORE_RAW_EVENTS, "true").unwrap();
        insert_events_batch(db.conn(), &[event("s1")]).unwrap();
        drop(db);
        let db = Database::open(&path).unwrap();
        assert_eq!(
            db.conn()
                .query_row("SELECT COUNT(*) FROM events", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );
    }

    #[test]
    fn purge_raw_events_respects_opt_in_and_retention() {
        let (_d, db) = open();
        let c = db.conn();
        create_session(c, "s1", "passive").unwrap();
        insert_events_batch(c, &[event("s1"), event("s1")]).unwrap();
        // Make one event 8 days old.
        c.execute(
            "UPDATE events SET created_at = strftime('%s','now') - 8*86400 WHERE id = (SELECT MIN(id) FROM events)",
            [],
        )
        .unwrap();

        set_setting(c, STORE_RAW_EVENTS, "true").unwrap();
        assert_eq!(purge_raw_events(c).unwrap(), 1);
        assert_eq!(purge_raw_events(c).unwrap(), 0);

        set_setting(c, STORE_RAW_EVENTS, "false").unwrap();
        assert_eq!(purge_raw_events(c).unwrap(), 1);
    }

    #[test]
    fn export_is_complete_and_excludes_salt() {
        let (_d, db) = open();
        let c = db.conn();
        create_session(c, "s1", "practice").unwrap();
        add_session_key_count(c, "s1", 5).unwrap();
        // More than the old 1000-row cap, including rows with zero attempts.
        for i in 0..1100 {
            upsert_bigram_stat(c, &format!("b{i}"), 0, i64::from(i % 2), None).unwrap();
        }
        insert_correction(
            c,
            &Correction {
                session_id: "s1".into(),
                typed_bigram: "teh".into(),
                intended_bigram: Some("the".into()),
                confidence: 1.0,
                source: "practice".into(),
            },
        )
        .unwrap();
        upsert_drill_card(
            c,
            &DrillCard {
                id: "d1".into(),
                prompt: "the".into(),
                target_keys: "th".into(),
                ease: 2.5,
                interval_days: 0,
                repetitions: 0,
                due_at: 0,
            },
        )
        .unwrap();

        let v: serde_json::Value = serde_json::from_str(&export_all_json(c).unwrap()).unwrap();
        assert_eq!(v["bigram_stats"].as_array().unwrap().len(), 1100);
        assert_eq!(v["corrections"][0]["intended_bigram"], "the");
        assert_eq!(v["drill_cards"][0]["id"], "d1");
        assert_eq!(v["sessions"][0]["key_count"], 5);
        assert!(!v["blocklist"].as_array().unwrap().is_empty());
        assert_eq!(v["settings"][STORE_RAW_EVENTS], "false");
        assert!(v["settings"].get(TITLE_HASH_SALT).is_none());
    }

    fn stat(c: &Connection, bigram: &str) -> BigramStat {
        c.query_row(
            "SELECT bigram, error_count, attempt_count, delay_p50_ms, delay_p95_ms
             FROM bigram_stats WHERE bigram = ?1",
            [bigram],
            |row| {
                Ok(BigramStat {
                    bigram: row.get(0)?,
                    error_count: row.get(1)?,
                    attempt_count: row.get(2)?,
                    delay_p50_ms: row.get(3)?,
                    delay_p95_ms: row.get(4)?,
                })
            },
        )
        .unwrap()
    }

    fn correction(typed: &str, intended: Option<&str>) -> Correction {
        Correction {
            session_id: "s1".into(),
            typed_bigram: typed.into(),
            intended_bigram: intended.map(Into::into),
            confidence: 0.75,
            source: "backspace".into(),
        }
    }

    #[test]
    fn percentile_interpolates() {
        assert_eq!(percentile(&[], 0.5), None);
        assert_eq!(percentile(&[7.0], 0.95), Some(7.0));
        assert_eq!(percentile(&[100.0, 200.0], 0.5), Some(150.0));
        let s: Vec<f64> = (1..=100).map(f64::from).collect();
        assert!((percentile(&s, 0.5).unwrap() - 50.5).abs() < 1e-9);
        assert!((percentile(&s, 0.95).unwrap() - 95.05).abs() < 1e-9);
    }

    #[test]
    fn delay_p50_p95_come_from_recent_samples() {
        let (_d, db) = open();
        let c = db.conn();
        // One huge outlier doesn't drag the median the way a running mean did.
        for d in [100.0, 110.0, 120.0, 130.0, 1900.0] {
            upsert_bigram_stat(c, "th", 0, 1, Some(d)).unwrap();
        }
        let s = stat(c, "th");
        assert_eq!(s.attempt_count, 5);
        assert_eq!(s.delay_p50_ms, Some(120.0));
        assert!((s.delay_p95_ms.unwrap() - 1546.0).abs() < 1e-9);

        // Count-only updates keep the estimate.
        upsert_bigram_stat(c, "th", 1, 1, None).unwrap();
        assert_eq!(stat(c, "th").delay_p50_ms, Some(120.0));

        // Only the most recent samples are kept.
        for _ in 0..DELAY_SAMPLES_PER_BIGRAM {
            upsert_bigram_stat(c, "th", 0, 1, Some(80.0)).unwrap();
        }
        let s = stat(c, "th");
        assert_eq!(s.delay_p50_ms, Some(80.0));
        assert_eq!(s.delay_p95_ms, Some(80.0));
        let kept: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM bigram_delay_samples WHERE bigram = 'th'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(kept, DELAY_SAMPLES_PER_BIGRAM);
    }

    #[test]
    fn errors_never_exceed_attempts() {
        let (_d, db) = open();
        let c = db.conn();
        upsert_bigram_stat(c, "ab", 1, 0, None).unwrap();
        assert_eq!(stat(c, "ab").error_count, 0);
        upsert_bigram_stat(c, "ab", 0, 2, None).unwrap();
        upsert_bigram_stat(c, "ab", 3, 0, None).unwrap();
        let s = stat(c, "ab");
        assert_eq!((s.error_count, s.attempt_count), (2, 2));
    }

    #[test]
    fn weak_bigrams_use_smoothed_rate_and_min_attempts() {
        let (_d, db) = open();
        let c = db.conn();
        // (bigram, errors, attempts): raw rates 1.0, 0.75, 0.3, 0.1, 0.0
        for (b, e, a) in [
            ("xq", 1, 1),
            ("zz", 3, 4),
            ("th", 30, 100),
            ("er", 1, 10),
            ("in", 0, 50),
        ] {
            upsert_bigram_stat(c, b, 0, a, None).unwrap();
            upsert_bigram_stat(c, b, e, 0, None).unwrap();
        }
        // xq/zz are under the minimum attempts; th (31/110) beats er (2/20).
        let order: Vec<String> = get_top_weak_bigrams(c, 10)
            .unwrap()
            .into_iter()
            .map(|s| s.bigram)
            .collect();
        assert_eq!(order, ["th", "er", "in"]);
        assert!(smoothed_error_rate(30, 100) > smoothed_error_rate(1, 10));

        // A small sample with a high raw rate is ranked below a well-attested one.
        upsert_bigram_stat(c, "qu", 0, 5, None).unwrap();
        upsert_bigram_stat(c, "qu", 2, 0, None).unwrap(); // 3/15 = 0.2 < 31/110
        let order: Vec<String> = get_top_weak_bigrams(c, 2)
            .unwrap()
            .into_iter()
            .map(|s| s.bigram)
            .collect();
        assert_eq!(order, ["th", "qu"]);
    }

    #[test]
    fn substitution_pairs_are_grouped_and_counted() {
        let (_d, db) = open();
        let c = db.conn();
        create_session(c, "s1", "passive").unwrap();
        for corr in [
            correction("hr", Some("he")),
            correction("hr", Some("he")),
            correction("hr", Some("he")),
            correction("tg", Some("th")),
            correction("hw", Some("he")),
            correction("x", None),
            correction("ab", Some("ab")),
        ] {
            insert_correction(c, &corr).unwrap();
        }
        let pairs = get_substitution_pairs(c, 10).unwrap();
        let sp = |t: &str, i: &str, n| SubstitutionPair {
            typed: t.into(),
            intended: i.into(),
            count: n,
        };
        assert_eq!(
            pairs,
            vec![sp("hr", "he", 3), sp("hw", "he", 1), sp("tg", "th", 1)]
        );
        assert_eq!(get_substitution_pairs(c, 1).unwrap().len(), 1);
    }

    #[test]
    fn migration_003_resets_timing_and_cleans_stats() {
        let dir = tempdir::Dir::new();
        let path = dir.path().join("t.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(include_str!("../migrations/001_initial.sql"))
                .unwrap();
            conn.execute_batch(include_str!("../migrations/002_privacy_hardening.sql"))
                .unwrap();
            conn.execute_batch(
                "CREATE TABLE _migrations (version INTEGER PRIMARY KEY, applied_at INTEGER NOT NULL DEFAULT 0);
                 INSERT INTO _migrations (version) VALUES (1), (2);
                 INSERT INTO bigram_stats (bigram, error_count, attempt_count, delay_p50_ms)
                 VALUES ('th', 9, 4, 150.0), ('e ', 0, 3, 90.0), ('he', 1, 5, NULL);",
            )
            .unwrap();
        }
        let db = Database::open(&path).unwrap();
        let c = db.conn();
        let th = stat(c, "th");
        assert_eq!(
            (th.error_count, th.attempt_count, th.delay_p50_ms),
            (4, 4, None)
        );
        assert_eq!(stat(c, "he").error_count, 1);
        let spaced: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM bigram_stats WHERE bigram = 'e '",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(spaced, 0);
        upsert_bigram_stat(c, "th", 0, 1, Some(42.0)).unwrap();
        assert_eq!(stat(c, "th").delay_p50_ms, Some(42.0));
    }

    #[test]
    fn streaks() {
        assert_eq!(compute_streaks(&[], 10), (0, 0));
        assert_eq!(compute_streaks(&[10, 9, 8, 5, 4], 10), (3, 3));
        // Today not yet practiced: yesterday keeps the streak alive.
        assert_eq!(compute_streaks(&[9, 8, 8], 10), (2, 2));
        // A missed day resets the current streak but keeps the best.
        assert_eq!(compute_streaks(&[1, 2, 3, 4, 8], 10), (0, 4));
        assert_eq!(compute_streaks(&[1, 2, 3, 4, 9], 10), (1, 4));
    }

    #[test]
    fn daily_progress_counts_only_practice_sessions() {
        let (_d, db) = open();
        let c = db.conn();
        let now = 1_700_000_000_i64; // arbitrary instant
        let today_start = now - now.rem_euclid(SECS_PER_DAY);
        let ins = |id: &str, start: i64, secs: i64, kind: &str| {
            c.execute(
                "INSERT INTO sessions (id, started_at, ended_at, session_type) VALUES (?1, ?2, ?3, ?4)",
                params![id, start, start + secs, kind],
            )
            .unwrap();
        };
        ins("a", today_start + 10, 120, "practice");
        ins("b", today_start + 500, 180, "drill");
        ins("p", today_start + 900, 3600, "passive");
        ins("y", today_start - 100, 60, "practice");
        let p = get_daily_progress(c, now, 0).unwrap();
        assert_eq!(p.goal_minutes, DEFAULT_DAILY_GOAL_MINUTES);
        assert!((p.today_minutes - 5.0).abs() < 1e-9);
        assert_eq!((p.current_streak, p.best_streak), (2, 2));

        set_setting(c, DAILY_GOAL_MINUTES, "25").unwrap();
        assert_eq!(get_daily_progress(c, now, 0).unwrap().goal_minutes, 25);

        // A timezone offset can move a session onto a different local day.
        let shifted = get_daily_progress(c, now, 86_000).unwrap();
        assert_ne!(shifted.today_minutes, p.today_minutes);
    }

    #[test]
    fn streaks_ignore_future_days_and_gaps() {
        // A future day (clock/timezone change) can't extend the current streak.
        assert_eq!(compute_streaks(&[9, 10, 11], 10), (2, 2));
        assert_eq!(compute_streaks(&[11], 10), (0, 0));
        // Gap in the middle: current is only the latest run.
        assert_eq!(compute_streaks(&[1, 2, 3, 6, 7], 7), (2, 3));
        // Two days ago is already broken.
        assert_eq!(compute_streaks(&[8], 10), (0, 1));
    }

    #[test]
    fn daily_progress_day_boundary_and_timezone() {
        let (_d, db) = open();
        let c = db.conn();
        let day = 19_700_i64 * SECS_PER_DAY; // a UTC midnight
        let ins = |id: &str, start: i64, secs: i64| {
            c.execute(
                "INSERT INTO sessions (id, started_at, ended_at, session_type) VALUES (?1, ?2, ?3, 'practice')",
                params![id, start, start + secs],
            )
            .unwrap();
        };
        // 23:30 UTC the day before, 10 minutes.
        ins("late", day - 1800, 600);
        // UTC: "now" is 00:10, so the 23:30 session is yesterday.
        let now = day + 600;
        let utc = get_daily_progress(c, now, 0).unwrap();
        assert_eq!(utc.today_minutes, 0.0);
        assert_eq!((utc.current_streak, utc.best_streak), (1, 1));
        // UTC+1: the same session is already "today" (00:30 local).
        let east = get_daily_progress(c, now, 3600).unwrap();
        assert!((east.today_minutes - 10.0).abs() < 1e-9);
        // UTC-1: now is 23:10 local the previous day; the session is at 22:30 local, same day.
        let west = get_daily_progress(c, now, -3600).unwrap();
        assert!((west.today_minutes - 10.0).abs() < 1e-9);
    }

    #[test]
    fn daily_progress_before_epoch_offsets_and_bad_goal() {
        let (_d, db) = open();
        let c = db.conn();
        // Zero, negative and garbage goals fall back to the default.
        for bad in ["0", "-3", "abc", ""] {
            set_setting(c, DAILY_GOAL_MINUTES, bad).unwrap();
            assert_eq!(
                get_daily_progress(c, 1_700_000_000, 0)
                    .unwrap()
                    .goal_minutes,
                DEFAULT_DAILY_GOAL_MINUTES
            );
        }
        // Negative local-day numbers (before the epoch) still bucket correctly.
        c.execute(
            "INSERT INTO sessions (id, started_at, ended_at, session_type) VALUES ('old', -100, -40, 'practice')",
            [],
        )
        .unwrap();
        let p = get_daily_progress(c, -50, 0).unwrap();
        assert!((p.today_minutes - 1.0).abs() < 1e-9);
        assert_eq!(p.current_streak, 1);
    }

    #[test]
    fn daily_progress_unended_session_adds_no_minutes() {
        let (_d, db) = open();
        let c = db.conn();
        let now = 1_700_000_000_i64;
        c.execute(
            "INSERT INTO sessions (id, started_at, session_type) VALUES ('open', ?1, 'practice')",
            [now - 10],
        )
        .unwrap();
        let p = get_daily_progress(c, now, 0).unwrap();
        assert_eq!(p.today_minutes, 0.0);
    }

    #[test]
    fn end_session_after_backdates_start() {
        let (_d, db) = open();
        let c = db.conn();
        create_session(c, "s", "practice").unwrap();
        end_session_after(c, "s", 90).unwrap();
        let (s, e): (i64, i64) = c
            .query_row(
                "SELECT started_at, ended_at FROM sessions WHERE id='s'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(e - s, 90);
    }

    #[test]
    fn csv_escaping() {
        assert_eq!(csv_escape("th"), "th");
        assert_eq!(csv_escape("a,b"), "\"a,b\"");
        assert_eq!(csv_escape("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(
            csv_escape(
                "l1
l2"
            ),
            "\"l1
l2\""
        );
        assert_eq!(csv_escape("=cmd"), "'=cmd");
        assert_eq!(csv_escape("-1,2"), "\"'-1,2\"");
        assert_eq!(csv_escape(""), "");
    }

    #[test]
    fn csv_export_rows() {
        let (_d, db) = open();
        let c = db.conn();
        upsert_bigram_stat(c, "th", 1, 2, None).unwrap();
        upsert_bigram_stat(c, "a,", 0, 1, None).unwrap();
        let csv = export_csv(c, "bigram_stats").unwrap();
        let mut lines = csv.split("\n");
        assert_eq!(
            lines.next().unwrap(),
            "bigram,error_count,attempt_count,delay_p50_ms,delay_p95_ms,updated_at"
        );
        assert!(csv.contains("\nth,1,2,,,"));
        assert!(csv.contains("\"a,\",0,1"));
        assert!(csv.ends_with('\n'));
        assert!(export_csv(c, "corrections")
            .unwrap()
            .starts_with("id,session_id"));
        assert!(export_csv(c, "sessions")
            .unwrap()
            .starts_with("id,started_at"));
        assert!(export_csv(c, "events").is_err());
    }

    fn run(session: &str, started_at: i64, wpm: f64, accuracy: f64) -> RunRecord {
        RunRecord {
            session_id: session.into(),
            kind: "practice".into(),
            started_at,
            wpm,
            accuracy,
            errors: 1,
            keystrokes: 50,
            duration_ms: 60_000.0,
            mode: None,
        }
    }

    #[test]
    fn migration_004_creates_runs_table() {
        let (_d, db) = open();
        let v: i64 = db
            .conn()
            .query_row("SELECT MAX(version) FROM _migrations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, 4);
        assert!(get_run_history(db.conn(), 30, 1_000_000)
            .unwrap()
            .is_empty());
        assert!(get_daily_summary(db.conn(), 30, 1_000_000)
            .unwrap()
            .is_empty());
        assert!(get_key_stats(db.conn()).unwrap().is_empty());
    }

    #[test]
    fn run_history_and_daily_summary_respect_window() {
        let (_d, db) = open();
        let c = db.conn();
        let now = 100 * 86_400 + 43_200;
        for s in ["a", "b", "c", "d"] {
            create_session(c, s, "practice").unwrap();
        }
        insert_run(c, &run("a", now - 40 * 86_400, 10.0, 90.0)).unwrap();
        insert_run(c, &run("b", now - 3_600, 40.0, 100.0)).unwrap();
        insert_run(c, &run("c", now - 1_800, 60.0, 90.0)).unwrap();
        insert_run(c, &run("d", now - 5 * 86_400, 20.0, 80.0)).unwrap();

        let hist = get_run_history(c, 30, now).unwrap();
        assert_eq!(
            hist.iter().map(|r| r.wpm).collect::<Vec<_>>(),
            vec![20.0, 40.0, 60.0]
        );
        assert_eq!(get_run_history(c, 90, now).unwrap().len(), 4);

        let daily = get_daily_summary(c, 30, now).unwrap();
        assert_eq!(daily.len(), 2);
        let last = daily.last().unwrap();
        assert_eq!(last.runs, 2);
        assert_eq!(last.avg_wpm, 50.0);
        assert_eq!(last.avg_accuracy, 95.0);
        assert_eq!(last.minutes, 2.0);
        assert!(daily[0].date < last.date);
    }

    #[test]
    fn delete_all_removes_runs() {
        let (_d, db) = open();
        let c = db.conn();
        create_session(c, "a", "practice").unwrap();
        insert_run(c, &run("a", 1_000, 30.0, 95.0)).unwrap();
        delete_all_user_data(c).unwrap();
        assert!(get_run_history(c, 100_000, 2_000).unwrap().is_empty());
    }

    #[test]
    fn key_stats_aggregate_by_second_char() {
        let (_d, db) = open();
        let c = db.conn();
        upsert_bigram_stat(c, "th", 1, 4, Some(100.0)).unwrap();
        upsert_bigram_stat(c, "eh", 0, 4, Some(200.0)).unwrap();
        upsert_bigram_stat(c, "he", 2, 2, None).unwrap();
        let stats = get_key_stats(c).unwrap();
        let h = stats.iter().find(|k| k.key == "h").unwrap();
        assert_eq!((h.attempts, h.errors), (8, 1));
        assert_eq!(h.avg_delay_ms, Some(150.0));
        let e = stats.iter().find(|k| k.key == "e").unwrap();
        assert_eq!((e.attempts, e.errors, e.avg_delay_ms), (2, 2, None));
    }

    #[test]
    fn huge_range_does_not_overflow() {
        let (_d, db) = open();
        let c = db.conn();
        create_session(c, "a", "practice").unwrap();
        insert_run(c, &run("a", 1_000, 30.0, 95.0)).unwrap();
        assert_eq!(get_run_history(c, i64::MAX, 2_000).unwrap().len(), 1);
        assert_eq!(get_daily_summary(c, i64::MAX, 2_000).unwrap().len(), 1);
        assert_eq!(window_start(-5, 2_000), 2_000);
        assert_eq!(window_start(i64::MAX, 0), -MAX_RANGE_DAYS * 86_400);
    }

    #[test]
    fn key_stats_merge_shifted_and_unshifted() {
        let (_d, db) = open();
        let c = db.conn();
        upsert_bigram_stat(c, "th", 1, 4, None).unwrap();
        upsert_bigram_stat(c, "tH", 1, 2, None).unwrap();
        let stats = get_key_stats(c).unwrap();
        assert_eq!(stats.len(), 1);
        assert_eq!(
            (stats[0].key.as_str(), stats[0].attempts, stats[0].errors),
            ("h", 6, 2)
        );
    }
}
