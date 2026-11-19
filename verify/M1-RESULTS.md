# M1 results (i5-1335U, 8 GB, Windows 11 build 26300, 150 % scale for automated runs)

## Automated
- `cargo test --lib`: 11 pass. `pnpm typecheck`: clean.
- `verify/run-m1-checks.ps1`: 12/12 pass (pill geometry and flags, pill click-through, card geometry, no focus steal, copy, card-only hotkeys, Quick Type enter/esc, Tutor canvas protected + click-through + destroyed on switch back).
- Hotkey conflict (rival app owns `Ctrl+Shift+Space`): app starts, warning reported, no crash.

## Manual (user-reported, 2026-11-19)
| Check | Result |
|---|---|
| Google Meet screen share: HUD visible to viewers? | Not visible (PASS) |
| Win+Shift+S snip: HUD in the snip? | Not in the snip (PASS) |
| Display scale changes (which scales not recorded) | "Perfectly working" (PASS, informal; automated suite was not rerun per scale) |

## Still open
OBS, Zoom/Teams, Win+PrintScreen, Game Bar; sleep/resume; monitor plug/unplug; mixed-DPI (no second monitor); RAM on a release build; 100/125/200 % automated reruns.

## RAM (embedded-frontend debug build, 3 fresh runs, whole process tree)
| State | Private commit (stable) | Private working set (noisy median) |
|---|---|---|
| Pill idle | 164 MB | 75 MB |
| Card open | 191 MB | 89 MB |
| Tutor + canvas | 235 MB | 103 MB |

Budget ~250 MB (stretch 120 MB).
