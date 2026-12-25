# Nem PvP Coach

Local desktop app for reviewing World of Warcraft arena combat logs, timelines, death recaps, and match trends.

![Windows x64](https://img.shields.io/badge/Windows-x64-2B7FFF?style=flat-square&labelColor=14181F&logo=windows&logoColor=white)
![macOS Universal](https://img.shields.io/badge/macOS-Universal_(Apple_Silicon_%26_Intel)-3A4252?style=flat-square&labelColor=14181F&logo=apple&logoColor=white)
[![Latest Release](https://img.shields.io/github/v/release/Nemreaper/Nem-PvP-Coach?style=flat-square&label=Release&labelColor=14181F&color=FF6A00)](https://github.com/Nemreaper/Nem-PvP-Coach/releases/latest)

[Download (Windows & macOS)](https://github.com/Nemreaper/Nem-PvP-Coach/releases/latest) · [Install guide](#download-and-install) · [Public review sample](app/samples/review.json) · [Nem's Nexus Discord](https://discord.gg/jCp23AmQ6P)

![Nem PvP Coach cover showing a real Solo Shuffle review](images/cover.png)

*Branded overview built from a real Solo Shuffle review. The full app capture is under Screenshots.*

<details>
<summary>Screenshots</summary>

![PvP Coach reviewing a Solo Shuffle round loss: the death recap, round timeline, health and control of all six players at the moment of death, and the casts around it](images/Arena-Review.png)

*Real app capture of the author's own Solo Shuffle on Mugambala, round 2, reviewed from the original combat log. The death recap lists the damage taken in the last five seconds. The arena state and the casts around 2:00 show what every player was doing at that moment, and the key cooldowns show what was still ready. Players appear by spec only.*

</details>

## Download and install

Grab the latest release for your OS from [GitHub Releases](https://github.com/Nemreaper/Nem-PvP-Coach/releases/latest):

| Platform | Download File | Install & Run |
|---|---|---|
| **Windows** (`x64`) | `Nem-PvP-Coach-vX.Y.Z-windows-x64.zip` | Extract anywhere and run `NemPvPCoach.exe` (portable, no installer; fonts and spell catalogs are bundled) |
| **macOS** (`Universal` — Apple Silicon & Intel) | `Nem-PvP-Coach-vX.Y.Z-macos-universal.zip` | Unzip and drag `Nem PvP Coach.app` into **Applications** |

> [!NOTE]
> **First launch on macOS (10 seconds):** These community builds aren't Apple-notarized, so macOS Gatekeeper may warn the first time you open the app.
> 1. **Right-click** `Nem PvP Coach.app` → **Open** (or open **System Settings → Privacy & Security → Open Anyway** on macOS Sequoia).
> 2. If macOS still says the app cannot be verified, run once in Terminal: `xattr -cr "/Applications/Nem PvP Coach.app"`
>
> **Windows SmartScreen:** If Windows warns on first run, click **More info** → **Run anyway**.

### Build from source

Requires the Rust toolchain (`cargo` / `rustc`):

```sh
cd app
cargo build --release
```

The binary is built under `app/target/release/`.

## Usage

Everything runs locally with SQLite storage and zero external uploads. Keep your original combat logs if you want full replay panels.

1. Launch Nem PvP Coach. It auto-detects your World of Warcraft folder (or click **Choose folder…** in **Settings → World of Warcraft logs**).
2. On the **Auto-log PvP matches** card (or anytime in **Settings**), click **Install NemPvPLogger** to install the bundled combat-logging addon in one click — or choose **Skip, I already log PvP** if you already use your own combat logger.
   - Pick which modes to log and import with the 6 toggles: **2v2 Arena**, **3v3 Arena**, **Solo Shuffle**, **Rated Battlegrounds**, **Battleground Blitz**, and **Unrated Battlegrounds**.
   - No slash commands are needed. Advanced Combat Logging turns on automatically, toggles filter app imports right away, and WoW applies disk-logging changes on next launch or `/reload`.
3. After a match, open **Matches** and click a match to open **Review** to inspect findings, death recaps, and the round timeline.

### What it covers

- **Automatic log import:** Watches your WoW `Logs` folder without modifying or locking files, importing 2v2 Arena, 3v3 Arena, Solo Shuffle, Rated Battlegrounds, Battleground Blitz, and Unrated Battlegrounds matches.
- **Match review & Mistakes engine (13 classes / 40 specs):** Covers all 13 Retail Midnight classes and 40 specs (including Demon Hunter Devourer) with prioritized coaching findings, spec compositions, interactive timelines, interrupt logs, crowd-control received, cooldown usage, and death recaps.
- **Trends:** Win/loss breakdowns by bracket, map, spec, and matchup alongside interrupt discipline, cooldown uptime, and recurring mistake patterns.
- **1-click match export (`.zip`):** Click **Export .zip** in Match Review (or right-click **Export match (.zip)** on the Matches list) to package only that match slice plus `match_meta.json` into `<data_dir>/exports/<YYYY-MM-DD>_<bracket>_<class>_<spec>.zip`, with a **Show in folder** toast. Share a single match in [Nem's Nexus Discord](https://discord.gg/jCp23AmQ6P) (`#log-submissions` private ticket) without uploading huge raw WoW logs.

## More Nem projects

**WoW Addons** ([Nem's Nexus Discord](https://discord.gg/jCp23AmQ6P)):
- [Nem: DPS Alerts](https://github.com/Nemreaper/NemDpsAlerts) · [Nem: Tank Alerts](https://github.com/Nemreaper/NemTankAlerts) · [Nem: Healer Alerts](https://github.com/Nemreaper/NemHealerAlerts) · [Nem: Pet Alerts](https://github.com/Nemreaper/NemPetAlerts) · [Nem: UI Swap](https://github.com/Nemreaper/NemUISwap)

**WoW Tools & Guides:**
- [Nem WoW Keybinds](https://github.com/Nemreaper/Nem-WoW-Keybinds) · [Nem WoW Forever Keybinds](https://github.com/Nemreaper/Nem-WoW-Forever-Keybinds) · [Nem Sim Coach](https://github.com/Nemreaper/Nem-Sim-Coach) · [Nem PvP Coach](https://github.com/Nemreaper/Nem-PvP-Coach) · [Nem: Blitz Caller](https://github.com/Nemreaper/Nem-Blitz-Caller)

**Editor Themes & Orca Plugins:**
- [Nem Obsidian for Orca](https://github.com/Nemreaper/Nem-Obsidian-Orca) · [Nem Obsidian for VS Code](https://github.com/Nemreaper/Nem-Obsidian-VSCode) · [Nem Voice for Orca](https://github.com/Nemreaper/Nem-Orca-Voice-Plugin)

## License

Bundled open-source fonts (Barlow and IBM Plex Mono) are distributed under the SIL Open Font License (`licenses/`).
