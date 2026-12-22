use crate::correction::{CorrectionCandidate, Inference, Inferrer};
use rusqlite::Connection;
use typr_db::{queries, Correction, KeyEvent};

/// Event type the capture layer uses for non-key caret moves (mouse clicks,
/// pausing); they only break the current run.
pub const MARKER_EVENT: &str = "marker";

/// Run a batch of captured events through a session's inferrer. Whatever is
/// still being typed stays in the inferrer for the next batch.
pub fn infer_batch(inferrer: &mut Inferrer, events: &[KeyEvent]) -> Inference {
    let mut out = Inference::default();
    for e in events {
        match e.event_type.as_str() {
            "press" => {
                inferrer.set_context(e.window_title_hash.as_deref(), &mut out);
                inferrer.push(&e.key_code, e.ts_monotonic, &mut out);
            }
            MARKER_EVENT => inferrer.push(&e.key_code, e.ts_monotonic, &mut out),
            _ => {}
        }
    }
    out
}

/// Roll one capture batch up into aggregates, carrying state across batches.
pub fn rollup_batch(
    conn: &Connection,
    session_id: &str,
    inferrer: &mut Inferrer,
    events: &[KeyEvent],
) -> Result<(), String> {
    let inference = infer_batch(inferrer, events);
    apply_inference(conn, session_id, &inference)
}

/// Roll up a complete, self-contained list of events.
pub fn rollup_session(
    conn: &Connection,
    session_id: &str,
    events: &[KeyEvent],
) -> Result<(), String> {
    let mut inferrer = Inferrer::new();
    let mut inference = infer_batch(&mut inferrer, events);
    inferrer.finish(&mut inference);
    apply_inference(conn, session_id, &inference)
}

/// Persist inferred corrections and bigram attempts. A correction is an error
/// on the bigram the user meant, plus the typed -> intended substitution.
pub fn apply_inference(
    conn: &Connection,
    session_id: &str,
    inference: &Inference,
) -> Result<(), String> {
    if inference.attempts.is_empty() && inference.corrections.is_empty() {
        return Ok(());
    }
    // Join the caller's transaction if there is one (SQLite can't nest BEGIN).
    let tx = if conn.is_autocommit() {
        Some(conn.unchecked_transaction().map_err(|e| e.to_string())?)
    } else {
        None
    };
    record_corrections(conn, session_id, &inference.corrections)?;
    for a in &inference.attempts {
        queries::upsert_bigram_stat(conn, &a.bigram, 0, 1, a.delay_ms)
            .map_err(|e| e.to_string())?;
    }
    match tx {
        Some(tx) => tx.commit().map_err(|e| e.to_string()),
        None => Ok(()),
    }
}

fn record_corrections(
    conn: &Connection,
    session_id: &str,
    candidates: &[CorrectionCandidate],
) -> Result<(), String> {
    for c in candidates {
        queries::insert_correction(
            conn,
            &Correction {
                session_id: session_id.to_string(),
                typed_bigram: c.typed_bigram.clone(),
                intended_bigram: c.intended_bigram.clone(),
                confidence: c.confidence,
                source: c.source.clone(),
            },
        )
        .map_err(|e| e.to_string())?;

        if let Some(intended) = &c.intended_bigram {
            queries::upsert_bigram_stat(conn, intended, 1, 1, None).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

pub fn rollup_practice_corrections(
    conn: &Connection,
    session_id: &str,
    candidates: &[CorrectionCandidate],
) -> Result<(), String> {
    record_corrections(conn, session_id, candidates)
}
