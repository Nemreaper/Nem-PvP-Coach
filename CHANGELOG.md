# Changelog

All notable changes to Nem PvP Coach are documented in this file.

## [0.7.0] - 2026-12-22

### Performance
- Cached filtered indices, records, and insights using borrowed slices and virtualized match rows, reducing 2,000-match release frame times from 182 ms to 0.18 ms on Matches and from 576 ms to 0.22 ms on Trends.
- Batched multi-file combat log imports into a single database reload.
- Restricted `UNIT_DIED` scan triggers to events inside arena start/end markers.

### Coaching Accuracy & Midnight 12.2 Readiness
- Derived missed-kick mistakes directly from recorded kick opportunities so 0/4 kicks counts accurately as 4 mistakes.
- Added a 6-second window to Medallion-then-control findings (`DATA_REVISION` bumped from `1` to `2` to trigger clean re-analysis of existing logs).
- Excluded unsupported game-build rounds from coaching trends with a clear notice in the Trends view.

### Data Safety & Reliability
- Skipped corrupt database rows with a warning instead of hiding all saved match history.
- Made settings writes atomic and backed up unparseable files to `settings.json.bad`.
- Added worker disconnect handling and per-file panic isolation (`catch_unwind`) during imports.
- Updated `NemPvPLogger` TOC comparison to ignore `\r` line-ending differences during status checks.
- Fixed Reset error handling and ordering so saved results remain visible if a reset fails.
- Switched egui match rows and context menus to stable match-derived IDs.
- Cleared failed "log missing" snapshots when refreshing.

### UI & Review Polish
- Refined layout, cast-causality presentation, mirror-spec and immunity clarity, keyboard navigation, Trends honesty, and visual polish across Review, Matches, Trends, Timeline, and Settings.

## [0.6.1] - 2026-12-18

- Excluded unpreventable deaths from Mistakes and clarified logger skip messaging.

## [0.6.0] - 2026-12-18

- Added 13-class Mistakes engine and 1-click Export Match (`.zip`).

## [0.5.0] - 2026-12-17

- Switched to Defender-safe update notifier with native browser launch (`ShellExecuteW`).
