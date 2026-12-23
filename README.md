# Typr

Personal typing coach that learns from your keystrokes **locally** and builds customized drills to correct your weak spots.

## Features

- **Native desktop app** (Tauri) � download an installer, no browser or server involved
- System-wide keystroke capture (Rust + `rdev`) that **starts automatically** with a privacy blocklist; pause/disable anytime
- **Aggregate-only storage** � passive capture rolls keystrokes up into per-bigram/per-key stats and never keeps an ordered keylog. Raw key events are an **opt-in** setting (off by default) with a configurable retention window
- **Hide-to-tray** � closing the window keeps capture running in the tray (see below)
- **Practice modes** � keybr-style practice that validates **every keystroke** (a wrong key is counted immediately and can't be "deleted away"), plus drills graded per bigram. Runs **auto-grade and auto-advance** � no submit button, no self-rating
- Passive backspace-correction inference of your error profile
- **Progress trends** � per-run WPM/accuracy history charted over time, plus per-key and per-finger stats
- **Keyboard layouts** � layout-aware heatmap and slow-bigram views
- **Goals** � set typing targets and track progress against them
- Spaced-repetition drills (SM-2) generated and scheduled automatically from your error profile
- **Exports** � complete export of your data (copy or download JSON) and delete-all; nothing leaves your machine

### Tray and window behavior

- The tray tooltip shows the capture state: **Typr — recording**, **paused** or **stopped**.
  The tray menu has **Open Typr**, **Pause capture / Resume capture**, and **Quit Typr**.
  Pausing from the tray, the global hotkey (default `Ctrl/Cmd+Shift+P`) or the app all
  update the tray.
- While capture is on, **closing the main window hides it to the tray** and capture keeps
  running. Use **Open Typr** to bring it back, and **Quit Typr** to exit (this flushes
  buffered stats first). With capture off, closing the window quits the app.
- macOS: capture needs Accessibility / Input Monitoring permission. If it's missing,
  Settings shows the error; grant the permission, then turn capture off and on.

## Stack

| Layer | Technology |
|-------|------------|
| Desktop | Tauri 2 + React + Vite + Tailwind |
| Capture | `typr-capture` (rdev, active-win) |
| Database | SQLite (`typr-db`), versioned migrations with upgrade tests |
| Analytics | `typr-analytics` (correction inference, rollups, ranking) |
| Drills | SM-2 spaced repetition (in the desktop app, `src/drill-engine.ts`) |

## Install (end users)

Typr is a **native desktop application**, not a web app — there is no localhost
or server to run. Grab the installer for your platform from the
[Releases](../../releases) page:

| Platform | Artifact |
|----------|----------|
| Windows | `.msi` / `.exe` |
| macOS | `.dmg` (Apple Silicon & Intel) |
| Linux | `.AppImage` / `.deb` |

Releases are built automatically by `.github/workflows/release.yml` whenever a
`v*` tag is pushed. (The `http://localhost:1420` URL you may see only exists
while *developing* — it's the Vite dev server that Tauri loads into the native
window. Production builds bundle the UI directly into the app.)

**You only download once.** Typr auto-updates: on launch it checks GitHub
Releases for a newer signed build and offers to install it in-app — no manual
re-download. See [docs/signing.md](docs/signing.md) for the maintainer setup
(signing keys + how to cut an update).

## Development (WSL Ubuntu — recommended)

The canonical dev environment is **WSL2** with the repo at `~/projects/typr` (Linux filesystem, not `/mnt/c`).

See **[docs/wsl-development.md](docs/wsl-development.md)** for the full guide.

```bash
# One-time (in an interactive WSL terminal — sudo will prompt for password):
cd ~/projects/typr
./scripts/setup-wsl.sh

# Daily:
cd ~/projects/typr/apps/desktop
npm run tauri dev
```

Open in Cursor: `\\wsl$\Ubuntu\home\<user>\projects\typr` (Remote - WSL).

### Windows-native (optional)

Requires [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) (C++ workload) for the MSVC linker. WSL is preferred if you want to avoid VS.

### Checks (same as CI)

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
node scripts/check-versions.mjs      # Cargo.toml / package.json / tauri.conf.json agree
cd apps/desktop && npm ci && npm run build && npm test
```

### Build

```bash
cd apps/desktop
npm run tauri build
```

## Project structure

```
typr/
├── apps/desktop/       # Tauri + React UI
├── crates/
│   ├── typr-capture/   # Global keyboard listener
│   ├── typr-db/        # SQLite schema & queries
│   └── typr-analytics/ # Error inference & rollups
└── docs/               # privacy.md, threat-model.md
```

## Privacy

See [docs/privacy.md](docs/privacy.md) and [docs/threat-model.md](docs/threat-model.md).

## License

MIT
