# Nem PvP Coach

Local desktop app for reviewing World of Warcraft arena combat logs, timelines, death recaps, and match trends.

[Download (Windows)](https://github.com/Nemreaper/Nem-PvP-Coach/releases/latest) · [Public review sample](app/samples/review.json) · [Nem's Nexus Discord](https://discord.gg/jCp23AmQ6P)

![Nem PvP Coach cover showing a real Solo Shuffle review](images/cover.png)

*Branded overview built from a real Solo Shuffle review. The full app capture is under Screenshots.*

<details>
<summary>Screenshots</summary>

![PvP Coach reviewing a Solo Shuffle round loss: the death recap, round timeline, health and control of all six players at the moment of death, and the casts around it](images/Arena-Review.png)

*Real app capture of the author's own Solo Shuffle on Mugambala, round 2, reviewed from the original combat log. The death recap lists the damage taken in the last five seconds. The arena state and the casts around 2:00 show what every player was doing at that moment, and the key cooldowns show what was still ready. Players appear by spec only.*

</details>

## Download and install

Download the latest portable Windows release from [GitHub Releases](https://github.com/Nemreaper/Nem-PvP-Coach/releases/latest):

1. Download `Nem-PvP-Coach-v*-windows-x64.zip` from the latest release.
2. Extract the ZIP to any folder.
3. Run `NemPvPCoach.exe` (no installer required; all fonts and spell catalogs are bundled).

### Build from source

Requires the Rust toolchain (`cargo` / `rustc`):

```powershell
cd app
cargo build --release
```

The executable is built at `app/target/release/NemPvPCoach.exe`.

## Usage

Everything runs locally with SQLite storage and zero external uploads. Keep your original combat logs if you want full replay panels.

1. Launch `NemPvPCoach.exe`, open **Settings**, and point it at your World of Warcraft `Logs` folder.
2. Enable combat logging for arena matches and turn on **Advanced Combat Logging** in WoW's Network settings.
3. After a match, open **Matches**, pick the game, and click **Review** to inspect findings, death recaps, and the round timeline.

### What it covers

- **Automatic log import:** Watches your WoW `Logs` folder without modifying or locking files, importing 2v2, 3v3, and Solo Shuffle matches.
- **Match review:** Spec compositions, prioritized coaching findings, interactive timelines, interrupt logs, crowd-control received, cooldown usage, and death recaps.
- **Trends:** Win/loss breakdowns by bracket, map, spec, and matchup alongside interrupt discipline, cooldown uptime, and recurring mistake patterns.

## More Nem projects

**WoW Addons** ([Nem's Nexus Discord](https://discord.gg/jCp23AmQ6P)):
- [Nem: DPS Alerts](https://github.com/Nemreaper/NemDpsAlerts) · [Nem: Tank Alerts](https://github.com/Nemreaper/NemTankAlerts) · [Nem: Healer Alerts](https://github.com/Nemreaper/NemHealerAlerts) · [Nem: Pet Alerts](https://github.com/Nemreaper/NemPetAlerts) · [Nem: UI Swap](https://github.com/Nemreaper/NemUISwap)

**WoW Tools & Guides:**
- [Nem WoW Keybinds](https://github.com/Nemreaper/Nem-WoW-Keybinds) · [Nem Sim Coach](https://github.com/Nemreaper/Nem-Sim-Coach) · [Nem PvP Coach](https://github.com/Nemreaper/Nem-PvP-Coach) · [Nem: Blitz Caller](https://github.com/Nemreaper/Nem-Blitz-Caller)

**Editor Themes & Orca Plugins:**
- [Nem Obsidian for Orca](https://github.com/Nemreaper/Nem-Obsidian-Orca) · [Nem Obsidian for VS Code](https://github.com/Nemreaper/Nem-Obsidian-VSCode) · [Nem Voice for Orca](https://github.com/Nemreaper/Nem-Orca-Voice-Plugin)

## License

Bundled open-source fonts (Barlow and IBM Plex Mono) are distributed under the SIL Open Font License (`licenses/` and `app/window/assets/fonts/`).
