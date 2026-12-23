# Changelog

Summary of the revamp phases landed after v0.3.1. Versions are not bumped yet.

## Unreleased

### Phase 6 — CI hardening, migration tests, release checks
- CI runs `cargo fmt --check`, `cargo clippy --workspace --all-targets -D warnings`
  and `cargo test` on Linux/Windows/macOS; frontend `npm ci`, build and tests on all three; cargo and npm caching.
- `typr-db` migration tests: empty DB, upgrade from every earlier version with data, idempotent reopen, rollback on failure.
- `scripts/check-versions.mjs` fails CI if Cargo, `package.json` and `tauri.conf.json` versions differ, and release builds if the tag isn't `v<version>`.

### Phase 5a — Progress and stats
- Per-run results (`runs` table) and progress trends on the dashboard.
- Per-key and per-finger stats; layout-aware keyboard heatmap.

### Phase 4 — Practice modes
- Multiple practice modes and per-bigram drill grading.

### Phase 3 — Capture robustness and lifecycle
- More robust capture, with hide-to-tray on window close while capturing and a tray that reflects recording/paused/stopped.

### Phase 2 — Analytics rewrite
- Rewritten correction inference, stats and bigram ranking; robust p50/p95 bigram timing from bounded delay samples.

### Phase 1 — Privacy hardening and complete export
- Aggregate-only passive storage; raw events are opt-in with retention; existing keylogs are purged on upgrade.
- Per-install salt for window-title hashes; complete data export and delete-all.

## 0.3.1
- Forest Ink UI theme, drill SM-2 scheduling fix, signed auto-updates.
