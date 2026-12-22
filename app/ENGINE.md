# Match coach engine

From `app`, run `cargo run --release -p cli` to import the default retail Logs tree into `coach.sqlite` and print JSON. Optional positional arguments are the Logs directory or one file, database path, and `--sample`. Use `--load` in place of the directory for cached history. `samples/review.json` has two detailed matches and records for all 16. The engine makes no network requests.

[The rule 2 audit](samples/findings.md) compares all 16 matches with the original review.

## Window integration

Add `engine = { path = "../engine" }` to the window crate. Run import on a background thread after a match. Load cached history at startup. Both calls return an owned, serializable `Report` with oldest matches first. Show `warnings` for unreadable sources.

```rust
fn refresh() -> engine::Result<engine::Report> {
    let report = engine::import(engine::DEFAULT_LOGS, "coach.sqlite")?;
    for m in &report.matches {
        println!("{} {} {:?} ({} rounds)", m.date, m.map, m.result, m.rounds.len());
    }
    Ok(report)
}
```

- **A1.** Use `Match.id` for selection. Show `complete`, `reason` and `result` (Win, Loss, Draw or Unknown). A partial Shuffle has an unknown lobby outcome even when individual rounds have winners. `Match.findings` contains up to three ranked facts with a one-based round number, time, confidence and tip. Hide the tip when empty. A match can have no findings. Kick timing, Precognition and death attribution use Medium confidence. Direct counts use High.
- **A2.** Each `Round` includes the local `own` spec, `allies` including self, `enemies`, and optional `team_mmr` in friendly then enemy order. Use `Spec::label()`. Times are milliseconds from the round start marker. `duration_ms` spans the round. Cooldown gaps use `active_ms` from first damage to a combatant until local death or round end. Unused ability tips require at least 60 active seconds and a full base or adjusted cooldown. `ready_unused_ms` is estimated time with at least one charge available. Missing estimates are null. `control_ms` merges overlaps including roots and disarms. Individual `Control` rows show fight share and whether the end was clipped. Trinkets list control ending within 100 ms. Death.damage includes Death.overkill. Rank by their difference per source. Absorbs are excluded.
- **A3.** `kicks` are attempts. `possible` contains low-confidence review prompts only. Fear and Chaos Bolt need a recorded start and completion, 500 ms free with estimated readiness, and positions no older than 1.5 seconds within modeled range. A same-target attempt within 500 ms after completion suppresses the prompt. Line of sight and intent are unknown.
- **A4.** `records(&matches)` recomputes filtered records. Each scored Shuffle round or completed arena counts once. `Score.n` excludes unknown outcomes. Use `small_sample` below five, `ranked_classes()` for eligible comparisons and `win_pct` from ten. Progress points use match IDs. Idle time sums ability milliseconds and can exceed fight duration.

## Evidence and limits

`engine/spells-v1.json` lists specs, eligibility, base recharge, charges, talent modifiers and sources. The [spell data](https://github.com/simulationcraft/simc/blob/midnight/engine/dbc/generated/sc_spell_data.inc) and [trait entries](https://github.com/simulationcraft/simc/blob/midnight/engine/dbc/generated/trait_data.inc) use build 12.1.7.71423. Single-use cooldowns count as one charge. Tooltip exceptions link individually. Observed minimum gaps come from the Dec 3–9 archives. All PvP readiness estimates remain low confidence because resets, haste and conditional access can change them. [Arena IDs](https://warcraft.wiki.gg/wiki/Zoneid) and [control variants](https://github.com/Tercioo/Details-Framework/blob/master/spells.lua) live in `catalog-v1.json`.

Only 3v3 and first Shuffle rounds have local evidence. Joining six-player rosters on the same map within five minutes is provisional. A lobby needs six scored rounds and an end. Blitz requires an explicit label. Zone changes alone cannot prove Blitz. Only Shuffle can score from a death. Missing local combatant data marks a round incomplete. Report.warnings covers missing identity and unsupported builds, which disable readiness estimates. Missing logging can hide matches. Reimport replaces partial copies and skips unfinished lines. `Round.replay` gives the source path and half-open byte range. Deleting logs preserves cached results but prevents replay or recalculation. Rule 2 retains original rows separately. Increment `RULE_VERSION` when changing the stored schema or rule contract; bump `DATA_REVISION` when spell data or finding logic changes without invalidating stored rows. Stored v5 rounds remain readable as a fallback when their source logs are gone, while trends and repeat-habit comparisons use only rounds from the current `(RULE_VERSION, DATA_REVISION)`.
