# Nem PvP Coach

Review your arena matches to find missed opportunities and decide what to improve next.

[Build and start the app](#building-from-source) · [Public review sample](app/samples/review.json)

![PvP Coach reviewing a Solo Shuffle round loss: the death recap, round timeline, health and control of all six players at the moment of death, and the casts around it](Docs/Images/Arena-Review.png)

*Real app capture of the author's own Solo Shuffle on Mugambala, round 2, reviewed from the original combat log. The death recap lists the damage taken in the last five seconds. The arena state and the casts around 2:00 show what every player was doing at that moment, and the key cooldowns show what was still ready. Players appear by spec only.*

## Availability and first use

**Source build available for Windows.** No packaged public release is available on this repository as of 2026-12-16. You need Rust and Cargo to build, plus your own WoW arena combat logs to review matches.

1. Build and launch the executable using the steps below.
2. Open **Settings** and choose your World of Warcraft log folder. Enable combat logging for your arena sessions and **Advanced Combat Logging** in WoW's network options.
3. After a recorded match, open **Matches**, select a match, then use **Review** to inspect findings and the timeline.

Keep the original combat logs for detailed replay. Saved findings remain local, and the app does not upload your logs.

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