use crate::DbError;
use rusqlite::{Connection, Transaction, TransactionBehavior};

const MIGRATION_001: &str = include_str!("../migrations/001_initial.sql");
const MIGRATION_002: &str = include_str!("../migrations/002_privacy_hardening.sql");
const MIGRATION_003: &str = include_str!("../migrations/003_bigram_timing_samples.sql");
const MIGRATION_004: &str = include_str!("../migrations/004_runs.sql");

/// Ordered schema migrations. Each runs exactly once; the highest applied
/// version is tracked in `_migrations`. Never edit an entry once shipped —
/// append a new one instead.
const MIGRATIONS: &[(i64, &str)] = &[
    (1, MIGRATION_001),
    (2, MIGRATION_002),
    (3, MIGRATION_003),
    (4, MIGRATION_004),
];

pub fn run(conn: &Connection) -> Result<(), DbError> {
    run_with(conn, MIGRATIONS)
}

fn run_with(conn: &Connection, migrations: &[(i64, &str)]) -> Result<(), DbError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS _migrations (
            version INTEGER PRIMARY KEY,
            applied_at INTEGER NOT NULL DEFAULT (strftime('%s', 'now'))
        );",
    )?;

    let version = current_version(conn);

    for &(v, sql) in migrations {
        if version >= v {
            continue;
        }
        if v == 1 {
            // 001 sets PRAGMAs (journal_mode), which can't run inside a transaction.
            conn.execute_batch(sql)?;
            conn.execute("INSERT INTO _migrations (version) VALUES (?1)", [v])?;
        } else {
            // IMMEDIATE takes the write lock up front; re-check the version under
            // it since the capture thread opens its own connection concurrently.
            let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
            if current_version(&tx) >= v {
                continue;
            }
            tx.execute_batch(sql)?;
            tx.execute("INSERT INTO _migrations (version) VALUES (?1)", [v])?;
            tx.commit()?;
        }
        if v == 2 {
            // Reclaim pages that held the purged keylog so it can't be recovered
            // from free space in the database file.
            conn.execute_batch("VACUUM;")?;
        }
    }

    Ok(())
}

fn current_version(conn: &Connection) -> i64 {
    conn.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM _migrations",
        [],
        |row| row.get(0),
    )
    .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tables(conn: &Connection) -> Vec<String> {
        let mut stmt = conn
            .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
            .unwrap();
        let rows = stmt.query_map([], |r| r.get::<_, String>(0)).unwrap();
        rows.map(|r| r.unwrap()).collect()
    }

    fn count(conn: &Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    fn upto(n: i64) -> Vec<(i64, &'static str)> {
        MIGRATIONS
            .iter()
            .copied()
            .filter(|&(v, _)| v <= n)
            .collect()
    }

    fn latest() -> i64 {
        MIGRATIONS.last().unwrap().0
    }

    #[test]
    fn migrations_are_sequential() {
        for (i, &(v, _)) in MIGRATIONS.iter().enumerate() {
            assert_eq!(v, i as i64 + 1);
        }
    }

    #[test]
    fn empty_db_gets_full_schema() {
        let conn = Connection::open_in_memory().unwrap();
        run(&conn).unwrap();
        assert_eq!(current_version(&conn), latest());
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM _migrations"), latest());
        assert_eq!(
            tables(&conn),
            [
                "_migrations",
                "app_blocklist",
                "bigram_delay_samples",
                "bigram_stats",
                "corrections",
                "drill_cards",
                "events",
                "runs",
                "sessions",
                "settings",
            ]
        );
        // Columns added by later migrations exist.
        conn.prepare("SELECT key_count FROM sessions").unwrap();
        conn.prepare("SELECT mode FROM runs").unwrap();
        assert_eq!(
            count(
                &conn,
                "SELECT COUNT(*) FROM settings WHERE key='store_raw_events' AND value='false'"
            ),
            1
        );
    }

    #[test]
    fn upgrade_from_each_version_preserves_data() {
        for start in 1..latest() {
            let conn = Connection::open_in_memory().unwrap();
            run_with(&conn, &upto(start)).unwrap();
            assert_eq!(current_version(&conn), start);

            conn.execute(
                "INSERT INTO sessions (id, started_at) VALUES ('s1', 100)",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO bigram_stats (bigram, attempt_count, error_count) VALUES ('th', 10, 2)",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO settings (key, value) VALUES ('custom', 'keep')",
                [],
            )
            .unwrap();

            run(&conn).unwrap();

            assert_eq!(current_version(&conn), latest(), "from v{start}");
            assert_eq!(
                count(&conn, "SELECT COUNT(*) FROM sessions WHERE id='s1'"),
                1
            );
            assert_eq!(
                count(
                    &conn,
                    "SELECT attempt_count FROM bigram_stats WHERE bigram='th'"
                ),
                10
            );
            assert_eq!(
                count(
                    &conn,
                    "SELECT error_count FROM bigram_stats WHERE bigram='th'"
                ),
                2
            );
            assert_eq!(
                count(
                    &conn,
                    "SELECT COUNT(*) FROM settings WHERE key='custom' AND value='keep'"
                ),
                1
            );
        }
    }

    #[test]
    fn v2_backfills_key_count_and_purges_events() {
        let conn = Connection::open_in_memory().unwrap();
        run_with(&conn, &upto(1)).unwrap();
        conn.execute("INSERT INTO sessions (id, started_at) VALUES ('s1', 1)", [])
            .unwrap();
        for i in 0..3 {
            conn.execute(
                "INSERT INTO events (session_id, key_code, event_type, ts_monotonic) VALUES ('s1', 'KeyA', 'down', ?1)",
                [i],
            )
            .unwrap();
        }
        run(&conn).unwrap();
        assert_eq!(
            count(&conn, "SELECT key_count FROM sessions WHERE id='s1'"),
            3
        );
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM events"), 0);
    }

    #[test]
    fn reopening_is_idempotent() {
        let conn = Connection::open_in_memory().unwrap();
        run(&conn).unwrap();
        let salt: String = conn
            .query_row(
                "SELECT value FROM settings WHERE key='title_hash_salt'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let before = tables(&conn);
        run(&conn).unwrap();
        run(&conn).unwrap();
        assert_eq!(tables(&conn), before);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM _migrations"), latest());
        let salt2: String = conn
            .query_row(
                "SELECT value FROM settings WHERE key='title_hash_salt'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(salt, salt2);
    }

    #[test]
    fn failing_migration_rolls_back() {
        let conn = Connection::open_in_memory().unwrap();
        let mut list = upto(latest());
        list.push((
            latest() + 1,
            "CREATE TABLE half_done (id INTEGER); INSERT INTO no_such_table VALUES (1);",
        ));
        assert!(run_with(&conn, &list).is_err());
        assert_eq!(current_version(&conn), latest());
        assert!(!tables(&conn).contains(&"half_done".to_string()));

        // The DB is still usable and a later good run succeeds.
        run(&conn).unwrap();
        assert_eq!(current_version(&conn), latest());
    }
}
