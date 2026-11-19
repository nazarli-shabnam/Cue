# Cue

Windows desktop AI assistant (Tauri v2 + Rust, React, Python sidecar):
- **Stealth copilot:** a small HUD that screen-sharing tools can't see and that never steals focus, with live transcription and instant answers.
- **Visual tutor:** a click-through overlay that draws target rings over any app and advances when you click the right spot.

Early stage. Conventions are in [CLAUDE.md](CLAUDE.md).

## Run
Needs Windows 10 2004+/11, Rust, Node 22+, pnpm, WebView2.

```powershell
pnpm install
pnpm tauri dev      # first build takes a few minutes; later ones ~15 s
```

The HUD appears top-center as a small pill. Debug builds show mock content (real transcript and answers arrive in M4/M5). Tray icon: show/hide HUD, switch mode, quit. If port 1420 is busy, stop the old Vite/Node process.

| Hotkey | Action |
|---|---|
| `Ctrl+Shift+Space` | Answer now / expand the card; press again to collapse |
| `Ctrl+Shift+K` | Quick Type: type a question (Enter asks, Esc cancels). The one time the HUD takes focus |
| `Ctrl+Shift+T` | Switch Copilot / Tutor |
| `Ctrl+Alt+Up/Down` | Scroll the card (claimed only while the card is open) |
| `Ctrl+Shift+C` | Copy the code block (claimed only while a code block is showing) |

Change them in `%APPDATA%\dev.cue.app\settings.json` (created on first run). A hotkey another app already owns is reported (amber `!` on the pill) instead of crashing.

## Test
```powershell
cd src-tauri; cargo test --lib; cd ..                      # unit tests
pnpm typecheck
# with `pnpm tauri dev` running:
powershell -STA -NoProfile -ExecutionPolicy Bypass -File verify\run-m1-checks.ps1   # drives the real hotkeys
powershell -NoProfile -File verify\measure-ram.ps1                                  # needs an embedded build, see script header
```
Debug builds can set `CUE_UNPROTECTED=1` to turn capture protection off for screenshots (the HUD is otherwise invisible to capture).

## Done
- **M0** spike (`spikes/m0-stealth`): capture-excluded, non-activating HUD; click-through canvas; physical-pixel accuracy.
- **M1** shell: pill/card HUD, hotkeys (always-on + card-only), Quick Type with focus restore, tray, settings, lazy Tutor canvas, re-assert on display change. 11 unit tests and 12 live checks pass.

## To do
- Manual checks: OBS, Zoom/Teams, other display scales, mixed-DPI, sleep/resume, monitor plug/unplug, 3 repeat RAM runs on a release build.
- M2 click/hotkey step verification, M3 sidecar, M4 audio transcription, M5 LLM answers.
- M6-M8 UI grounding model (UIA first, fine-tuned Florence-2), M9 tutorial-to-overlay, M10 packaging.
