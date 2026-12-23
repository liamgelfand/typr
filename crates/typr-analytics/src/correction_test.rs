#[cfg(test)]
mod tests {
    use crate::correction::{
        infer_corrections_from_buffer, practice_errors, BigramAttempt, CorrectionCandidate,
        Inference, Inferrer, KeyBufferEntry,
    };
    use crate::rollup::{infer_batch, rollup_batch, rollup_session, MARKER_EVENT};
    use typr_db::{queries, Database, KeyEvent};

    /// Keys typed 100ms apart starting at `t0` seconds.
    fn keys(t0: f64, ks: &[&str]) -> Vec<(String, f64)> {
        ks.iter()
            .enumerate()
            .map(|(i, k)| (k.to_string(), t0 + i as f64 * 0.1))
            .collect()
    }

    fn run(ks: &[(String, f64)]) -> Inference {
        let mut inf = Inferrer::new();
        let mut out = Inference::default();
        for (k, ts) in ks {
            inf.push(k, *ts, &mut out);
        }
        inf.finish(&mut out);
        out
    }

    fn bigrams(out: &Inference) -> Vec<&str> {
        out.attempts.iter().map(|a| a.bigram.as_str()).collect()
    }

    fn fix(typed: &str, intended: &str, confidence: f64) -> CorrectionCandidate {
        CorrectionCandidate {
            typed_bigram: typed.into(),
            intended_bigram: Some(intended.into()),
            confidence,
            source: "backspace".into(),
        }
    }

    fn press(key: &str, ts: f64, window: Option<&str>) -> KeyEvent {
        KeyEvent {
            session_id: "s1".into(),
            key_code: key.into(),
            event_type: "press".into(),
            ts_monotonic: ts,
            app_bundle: None,
            window_title_hash: window.map(Into::into),
        }
    }

    fn presses(t0: f64, ks: &[&str]) -> Vec<KeyEvent> {
        keys(t0, ks)
            .into_iter()
            .map(|(k, ts)| press(&k, ts, Some("w1")))
            .collect()
    }

    #[test]
    fn simple_typo_and_fix_blames_intended_bigram() {
        // "thr" <BS> "e": the last typed char was the wrong one.
        let out = run(&keys(0.0, &["t", "h", "r", "Backspace", "e", " "]));
        assert_eq!(out.corrections, vec![fix("hr", "he", 0.75)]);
        // "he" was recorded through the correction; "hr" was never kept.
        assert_eq!(bigrams(&out), ["th"]);
        assert!((out.attempts[0].delay_ms.unwrap() - 100.0).abs() < 1e-6);
    }

    #[test]
    fn multi_char_delete_blames_earliest_deleted_char() {
        let out = run(&keys(
            0.0,
            &["t", "h", "i", "e", "Backspace", "Backspace", "e"],
        ));
        assert_eq!(out.corrections, vec![fix("hi", "he", 0.6)]);
    }

    #[test]
    fn legacy_buffer_api_uses_last_char() {
        let buffer: Vec<KeyBufferEntry> = keys(0.0, &["t", "h", "w", "Backspace", "e"])
            .into_iter()
            .map(|(key, ts)| KeyBufferEntry { key, ts })
            .collect();
        assert_eq!(
            infer_corrections_from_buffer(&buffer),
            vec![fix("hw", "he", 0.75)]
        );
    }

    #[test]
    fn bare_backspace_is_not_an_error() {
        // Nothing follows.
        assert!(run(&keys(0.0, &["t", "h", "e", "Backspace"]))
            .corrections
            .is_empty());
        // Followed by other edits rather than a replacement.
        for next in ["Return", "LeftArrow", " ", "Comma", "CtrlBackspace"] {
            let out = run(&keys(0.0, &["t", "h", "r", "Backspace", next, "e"]));
            assert!(out.corrections.is_empty(), "{next}");
        }
        // Same char retyped: nothing was wrong with it.
        assert!(run(&keys(0.0, &["t", "h", "e", "Backspace", "e"]))
            .corrections
            .is_empty());
        // Deleted back to the start of the word: no bigram to blame.
        assert!(run(&keys(0.0, &["x", "Backspace", "a"]))
            .corrections
            .is_empty());
    }

    #[test]
    fn replacement_outside_window_is_not_an_error() {
        let ks = vec![
            ("t".to_string(), 0.0),
            ("h".to_string(), 0.1),
            ("r".to_string(), 0.2),
            ("Backspace".to_string(), 0.3),
            ("e".to_string(), 2.5),
        ];
        let out = run(&ks);
        assert!(out.corrections.is_empty());
        // The pair still counts as typed, just not timed.
        assert_eq!(
            out.attempts.last(),
            Some(&BigramAttempt {
                bigram: "he".into(),
                delay_ms: None
            })
        );
    }

    #[test]
    fn ctrl_backspace_discards_the_word() {
        let out = run(&keys(0.0, &["t", "e", "h", "CtrlBackspace", "t", "h", "e"]));
        assert!(out.corrections.is_empty());
        assert_eq!(bigrams(&out), ["th", "he"]);
    }

    #[test]
    fn punctuation_and_unknown_keys_break_pairs() {
        for sep in [
            "Comma",
            "Dot",
            "Return",
            "Tab",
            "UpArrow",
            "Delete",
            "Escape",
            "F5",
            "Chord",
            "MouseClick",
        ] {
            let out = run(&keys(0.0, &["a", sep, "b"]));
            assert!(bigrams(&out).is_empty(), "{sep}");
        }
        // A backspace after a break can't reach back into the old run.
        let out = run(&keys(0.0, &["a", "b", "Return", "Backspace", "c"]));
        assert!(out.corrections.is_empty());
        assert_eq!(bigrams(&out), ["ab"]);
    }

    #[test]
    fn space_is_a_word_boundary() {
        let out = run(&keys(0.0, &["o", "f", " ", "a", "n", " ", " ", "x"]));
        assert_eq!(bigrams(&out), ["of", "an"]);
        assert!(out.attempts.iter().all(|a| !a.bigram.contains(' ')));
    }

    #[test]
    fn backspacing_over_space_reopens_the_word() {
        let out = run(&keys(
            0.0,
            &[
                "t",
                "e",
                "h",
                " ",
                "Backspace",
                "Backspace",
                "Backspace",
                "h",
                "e",
                " ",
            ],
        ));
        assert_eq!(out.corrections, vec![fix("te", "th", 0.6)]);
        assert_eq!(bigrams(&out), ["he"]);
    }

    #[test]
    fn modifiers_do_not_break_and_case_is_folded() {
        let out = run(&keys(0.0, &["ShiftLeft", "T", "h", "CapsLock", "E"]));
        assert_eq!(bigrams(&out), ["th", "he"]);
        assert!(out.attempts.iter().all(|a| a.delay_ms.is_some()));
    }

    #[test]
    fn timing_ignores_pauses_and_bounces() {
        let ks = vec![
            ("a".to_string(), 0.0),
            ("b".to_string(), 0.001), // 1ms: bounce
            ("c".to_string(), 3.0),   // thinking pause
            ("d".to_string(), 3.15),
        ];
        let out = run(&ks);
        let delays: Vec<_> = out
            .attempts
            .iter()
            .map(|a| a.delay_ms.map(f64::round))
            .collect();
        assert_eq!(bigrams(&out), ["ab", "bc", "cd"]);
        assert_eq!(delays, [None, None, Some(150.0)]);
    }

    #[test]
    fn batch_boundaries_keep_corrections_and_timing() {
        let all = presses(0.0, &["t", "h", "r", "Backspace", "e", " ", "a", "t"]);
        let mut one_shot = Inferrer::new();
        let mut expected = infer_batch(&mut one_shot, &all);
        one_shot.finish(&mut expected);

        for split in 1..all.len() {
            let mut inf = Inferrer::new();
            let mut a = infer_batch(&mut inf, &all[..split]);
            let b = infer_batch(&mut inf, &all[split..]);
            a.attempts.extend(b.attempts);
            a.corrections.extend(b.corrections);
            inf.finish(&mut a);
            assert_eq!(a.corrections, expected.corrections, "split at {split}");
            assert_eq!(a.attempts, expected.attempts, "split at {split}");
        }
        assert_eq!(expected.corrections, vec![fix("hr", "he", 0.75)]);
        assert_eq!(bigrams(&expected), ["th", "at"]);
        assert!(expected.attempts.iter().all(|a| a.delay_ms.is_some()));
    }

    #[test]
    fn window_change_and_markers_break_runs() {
        let mut events = vec![press("a", 0.0, Some("w1")), press("b", 0.1, Some("w2"))];
        let mut marker = press("MouseClick", 0.2, None);
        marker.event_type = MARKER_EVENT.into();
        events.push(marker);
        events.push(press("c", 0.3, Some("w2")));
        let mut inf = Inferrer::new();
        let mut out = infer_batch(&mut inf, &events);
        inf.finish(&mut out);
        assert!(out.attempts.is_empty());
    }

    #[test]
    fn practice_mode_finds_mismatch() {
        let errors = practice_errors("the", "tha");
        assert!(!errors.is_empty());
    }

    /// Self-cleaning temp database.
    struct TempDb(std::path::PathBuf, Database);
    impl TempDb {
        fn new() -> Self {
            use std::sync::atomic::{AtomicUsize, Ordering};
            static N: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "typr-analytics-test-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::SeqCst)
            ));
            let db = Database::open(dir.join("t.db")).unwrap();
            queries::create_session(db.conn(), "s1", "passive").unwrap();
            Self(dir, db)
        }
    }
    impl Drop for TempDb {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn counts(db: &Database, bigram: &str) -> Option<(i64, i64)> {
        db.conn()
            .query_row(
                "SELECT error_count, attempt_count FROM bigram_stats WHERE bigram = ?1",
                [bigram],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok()
    }

    #[test]
    fn rollup_records_error_on_intended_bigram_and_substitution() {
        let t = TempDb::new();
        let db = &t.1;
        let mut inf = Inferrer::new();
        let first = presses(0.0, &["t", "h", "r", "Backspace", "e", " ", "t", "h"]);
        // Second batch carries on the word typed at the end of the first.
        let second = presses(0.8, &["e", "Return"]);
        rollup_batch(db.conn(), "s1", &mut inf, &first).unwrap();
        rollup_batch(db.conn(), "s1", &mut inf, &second).unwrap();

        assert_eq!(counts(db, "he"), Some((1, 2)));
        assert_eq!(counts(db, "th"), Some((0, 2)));
        assert_eq!(counts(db, "hr"), None);
        let subs = queries::get_substitution_pairs(db.conn(), 10).unwrap();
        assert_eq!(subs.len(), 1);
        assert_eq!(
            (
                subs[0].typed.as_str(),
                subs[0].intended.as_str(),
                subs[0].count
            ),
            ("hr", "he", 1)
        );
        let slow = queries::get_slow_bigrams(db.conn(), 10).unwrap();
        let th = slow.iter().find(|s| s.bigram == "th").unwrap();
        assert!((th.delay_p50_ms.unwrap() - 100.0).abs() < 1e-6);
    }

    #[test]
    fn rollup_session_flushes_trailing_word() {
        let t = TempDb::new();
        rollup_session(t.1.conn(), "s1", &presses(0.0, &["o", "k"])).unwrap();
        assert_eq!(counts(&t.1, "ok"), Some((0, 1)));
    }
}
