-- Robust bigram timing and capped error counts.
--
-- delay_p50_ms used to be a running (old + new) / 2 average that also took in
-- thinking pauses of up to 5s, so it was neither a median nor stable. Keep a
-- bounded window of recent inter-key delay samples per bigram instead and
-- derive p50/p95 from it on write.

CREATE TABLE IF NOT EXISTS bigram_delay_samples (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    bigram TEXT NOT NULL,
    delay_ms REAL NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_bigram_delay_samples_bigram ON bigram_delay_samples(bigram, id);

-- The old averages can't be turned into percentiles; start them over.
UPDATE bigram_stats SET delay_p50_ms = NULL, delay_p95_ms = NULL;

-- Passive capture used to pair keys across spaces ("e ", " t"); those aren't
-- bigrams we train.
DELETE FROM bigram_stats WHERE instr(bigram, ' ') > 0;

-- A bigram can't be missed more often than it was attempted.
UPDATE bigram_stats SET error_count = attempt_count WHERE error_count > attempt_count;
