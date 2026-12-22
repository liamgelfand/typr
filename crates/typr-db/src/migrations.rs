use crate::DbError;
use rusqlite::{Connection, Transaction, TransactionBehavior};

const MIGRATION_001: &str = include_str!("../migrations/001_initial.sql");
const MIGRATION_002: &str = include_str!("../migrations/002_privacy_hardening.sql");
const MIGRATION_003: &str = include_str!("../migrations/003_bigram_timing_samples.sql");
const MIGRATION_004: &str = include_str!("../migrations/004_runs.sql");

/// Ordered schema migrations. Each runs exactly once; the highest applied
/// version is tracked in `_migrations`. Never edit an entry once shipped —
/// append a new one instead.
const MIGRATIONS: &[(i64, &str)] = &[(1, MIGRATION_001), (2, MIGRATION_002), (3, MIGRATION_003),
    (4, MIGRATION_004),
];

pub fn run(conn: &Connection) -> Result<(), DbError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS _migrations (
            version INTEGER PRIMARY KEY,
            applied_at INTEGER NOT NULL DEFAULT (strftime('%s', 'now'))
        );",
    )?;

    let version = current_version(conn);

    for &(v, sql) in MIGRATIONS {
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
