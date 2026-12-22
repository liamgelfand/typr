# Typr Privacy Policy

**Last updated:** 2026-12-22

Typr is a **local-first** typing coach. Your keystroke data stays on your device unless you explicitly export it.

## What we store locally

- Inferred typing corrections and bigram statistics (error counts and timing)
- Sessions (start/end time, type, and a keystroke **count**)
- Practice session results and spaced-repetition drill cards
- Your settings and app blocklist patterns
- A random per-install salt used to hash window titles (never exported)

By default Typr does **not** keep a log of your keystrokes. Captured keys are
held in memory for a few seconds, rolled up into the aggregates above, and
discarded. No ordered record of what you typed is written to disk.

### Optional raw keystroke log (off by default)

If you turn on **Keep raw keystroke log** in Settings (`store_raw_events`),
Typr also stores each key press (key, timestamp, salted window-title hash).
These events are deleted once they are older than 7 days
(`raw_events_retention_days`). Old events are purged at startup and every hour.
Turning the setting off deletes every stored event immediately.

Upgrading to this version deletes any raw key events written by earlier
versions, once.

## What we never store

- An ordered keystroke log, unless you opt in (see above)
- Raw window titles (only a salted SHA-256 hash, truncated to 16 hex chars)
- Keystrokes from blocklisted apps (password managers, terminals, etc.)
- Keystrokes when the active window can't be identified (capture fails closed)
- Cloud uploads of keystroke data (no Typr server receives your typing)

The active window is checked against the blocklist about every 250 ms rather
than on every key press, and capture fails closed around those checks:

- Nothing is captured until the first check after capture starts or resumes,
  or if checks stop happening (a result older than 1 second is ignored).
- A mouse click or Alt/Cmd/Win app switch stops capture until the window has
  been checked again.
- A key is only kept if the check *after* it still sees the same allowed
  window; keys typed just before an unnoticed window switch are discarded.
- **Pausing** capture, or changing the blocklist, discards every keystroke not
  yet saved (roughly the last few seconds, plus anything held back after a
  database error). A batch already being written at that moment is still saved.

## What you control

- **Pause / stop capture** at any time via the tray menu or in-app controls
- **App blocklist** — add patterns to exclude sensitive applications
- **Export**: download a JSON file with all bigram stats, corrections, drill
  cards, sessions, your blocklist and settings (excluding the title-hash salt).
  Raw key events are not exported.
- **Delete all data**: wipe stats, corrections, drill cards, sessions and any
  raw events from Settings. This also stops capture and leaves it off
  (`capture_enabled = false`). Your blocklist and other settings are kept.

## Optional telemetry

If you opt in (default: **off**), Typr may send crash reports via Sentry containing:

- App version and OS
- Stack traces

Crash reports **never** include keystroke content or database contents.

## Contact

For privacy questions, open an issue in the project repository.
