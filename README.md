# Nem PvP Coach

A lightweight, local-first Windows desktop app for reviewing World of Warcraft arena combat logs.

## What It Does
- **Local combat-log import**: Watches your World of Warcraft `Logs` folder without modifying or locking log files, importing 2v2, 3v3, and Solo Shuffle matches automatically.
- **Match review**: Breaks down match outcomes, spec compositions, prioritized coaching findings, interactive timelines, interrupt logs, crowd-control received, cooldown usage, and death recaps.
- **Trends & progress**: Tracks win/loss records by bracket, map, spec, and matchup alongside interrupt discipline, cooldown uptime, and recurring mistake patterns.
- **Offline & private**: Runs entirely on your machine with local SQLite storage and no external network telemetry.

## Building from Source

Requires the Rust toolchain (`cargo` / `rustc`).

```powershell
cd app
cargo build --release
```

The compiled binary is written to `app/target/release/NemPvPCoach.exe`.

## Licenses

Bundled open-source fonts (Barlow and IBM Plex Mono) are distributed under the SIL Open Font License; full license texts are included in `licenses/` and `app/window/assets/fonts/`.