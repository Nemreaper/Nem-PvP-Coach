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
| **Windows** (`x64` — Installer, recommended) | `Nem-PvP-Coach-vX.Y.Z-windows-x64-setup.exe` | Run the per-user installer (no admin prompt; adds a Start Menu shortcut and optional Desktop shortcut; works seamlessly with in-app updates) |
| **Windows** (`x64` — Portable) | `Nem-PvP-Coach-vX.Y.Z-windows-x64.zip` | Extract anywhere and run `NemPvPCoach.exe` (portable, no installer; fonts and spell catalogs are bundled) |
| **macOS** (`Universal` — Apple Silicon & Intel) | `Nem-PvP-Coach-vX.Y.Z-macos-universal.zip` | Unzip and drag `Nem PvP Coach.app` into **Applications** |

> [!IMPORTANT]
> **macOS First-Launch (Unsigned App)**
>
> Community builds are ad-hoc signed rather than Apple-notarized, so macOS Gatekeeper quarantines downloaded `.app` bundles and may report the app as unverified or damaged on first launch.
>
> 1. Unzip the download and copy `Nem PvP Coach.app` into `/Applications`.
> 2. Open **Terminal** and clear the quarantine attribute once:
>    ```bash
>    xattr -cr "/Applications/Nem PvP Coach.app"
>    ```
> 3. Launch **Nem PvP Coach** from `/Applications`.
>
> **Alternative (no Terminal):** Try opening `Nem PvP Coach.app` once, then open **System Settings -> Privacy & Security -> Open Anyway**.

- **Uninstall (Windows installer):** Close Nem PvP Coach first, then remove it from Windows **Installed apps / Add or Remove Programs**. Your saved settings and match history in `%LOCALAPPDATA%\NemPvPCoach` are kept by default unless you opt in to delete them during uninstall. In-app updates swap `NemPvPCoach.exe` in place without changing the version number shown in Add or Remove Programs until `Setup.exe` is re-run (the app always displays its live version).

> [!NOTE]
> **Windows SmartScreen:** If Windows warns on first run, click **More info** -> **Run anyway**.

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
   - Pick which modes to log and import with the 6 toggles: **2v2 Arena**, **3v3 Arena**, and **Solo Shuffle** (full coaching), plus **Rated Battlegrounds**, **Battleground Blitz**, and **Unrated Battlegrounds** (**Auto-log only (no coaching)**).
   - No slash commands are needed. Advanced Combat Logging turns on automatically, toggles filter app imports right away, and WoW applies disk-logging changes on next launch or `/reload`.
3. After a match, open **Matches** and click a match to open **Review** to inspect mistakes, death recaps, and the round timeline. You can dismiss individual mistakes locally with **Not fair** or mute specific rules in **Settings → Coaching rules**.

### What it covers

- **Automatic log import:** Watches your WoW `Logs` folder without modifying or locking files. Coaching rules run on Arena (2v2, 3v3, Skirmish) and Solo Shuffle; Battlegrounds (Rated Battlegrounds, Battleground Blitz, Unrated Battlegrounds) are **Auto-log only (no coaching)**.
- **Match review & Mistakes engine (13 classes / 40 specs):** Covers all 13 Retail Midnight classes and 40 specs (including Demon Hunter Devourer) with impact-sorted coaching mistakes, spec compositions, interactive timelines, interrupt logs, crowd-control received, cooldown usage, and death recaps.
- **Patch-day verification pause:** On unverified WoW patch builds, coaching pauses automatically until the new patch's spell tables are verified (recaps and timelines still load). Check for an app update in **Settings** or export a match `.zip` for review.
- **Trends:** Arena and Solo Shuffle win/loss breakdowns by bracket, map, spec, and matchup alongside interrupt discipline, cooldown uptime, and recurring mistake patterns.
- **Built-in local recording & WarcraftRecorder replays:** Opt-in local Arena & Solo Shuffle recording on Windows saves to your OS Videos folder (`<OS Videos>\Nem-PvP-Coach` by default, configurable in **Settings → Local Replays** or `--recording-dir <PATH>`) with a configurable FIFO storage cap and per-match pinning. Also links locally recorded WarcraftRecorder `.mp4` + `.json` files to your Arena, Solo Shuffle, and Battleground matches with zero cloud storage, zero accounts, and strictly read-only access (recordings are never uploaded, edited, deleted, or included in `.zip` exports). Auto-detects your local WarcraftRecorder folder or lets you choose one in **Settings → Local Replays** (or pass `--replays <PATH>`). Launches playback in your installed local player (`mpv` with live Timeline scrubbing, playhead tracking, and round auto-follow; `ffplay`; `VLC`; `OS Default` with timestamp copy; or a custom executable), with adjustable **Mistake lead-in**, per-replay `±0.5 s` sync nudges, and Review hotkeys (`V` to watch the focused moment, `Space` to play/pause `mpv`).
- **1-click match export (`.zip`):** Click **Export .zip** in Match Review (or right-click **Export match (.zip)** on the Matches list) to package only that match slice plus `match_meta.json` into `<data_dir>/exports/<YYYY-MM-DD>_<bracket>_<class>_<spec>.zip`, with a **Show in folder** toast. **Privacy notice:** exported `.zip` archives contain raw combat logs with real character names, realm names, and player IDs — share them only in private tickets such as [Nem's Nexus Discord](https://discord.gg/jCp23AmQ6P) (`#log-submissions`), not in public channels.

## More Nem projects

**WoW Addons** ([Nem's Nexus Discord](https://discord.gg/jCp23AmQ6P)):
- [Nem: DPS Alerts](https://github.com/Nemreaper/NemDpsAlerts) · [Nem: Tank Alerts](https://github.com/Nemreaper/NemTankAlerts) · [Nem: Healer Alerts](https://github.com/Nemreaper/NemHealerAlerts) · [Nem: Pet Alerts](https://github.com/Nemreaper/NemPetAlerts) · [Nem: UI Swap](https://github.com/Nemreaper/NemUISwap)

**WoW Tools & Guides:**
- [Nem WoW Keybinds](https://github.com/Nemreaper/Nem-WoW-Keybinds) · [Nem WoW Forever Keybinds](https://github.com/Nemreaper/Nem-WoW-Forever-Keybinds) · [Nem Sim Coach](https://github.com/Nemreaper/Nem-Sim-Coach) · [Nem PvP Coach](https://github.com/Nemreaper/Nem-PvP-Coach) · [Nem: Blitz Caller](https://github.com/Nemreaper/Nem-Blitz-Caller)

**Editor Themes & Orca Plugins:**
- [Nem Obsidian for Orca](https://github.com/Nemreaper/Nem-Obsidian-Orca) · [Nem Obsidian for VS Code](https://github.com/Nemreaper/Nem-Obsidian-VSCode) · [Nem Voice for Orca](https://github.com/Nemreaper/Nem-Orca-Voice-Plugin)

## License

Bundled open-source fonts (Barlow and IBM Plex Mono) are distributed under the SIL Open Font License (`licenses/`).
