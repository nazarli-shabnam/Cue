# Cue

Windows desktop AI assistant (Tauri v2 + Rust, React, Python sidecar):
- **Stealth copilot:** a small HUD that screen-sharing tools can't see and that never steals focus, with live transcription and instant answers.
- **Visual tutor:** a click-through overlay that draws target rings over any app and advances when you click the right spot.

Early stage. Conventions are in [CLAUDE.md](CLAUDE.md).

## Run the current spike (M0)
Needs Windows 10 2004+/11, Rust, Node 22+, pnpm, WebView2.

```powershell
cd spikes\m0-stealth
pnpm install
pnpm tauri dev     # first build takes a few minutes
```

The HUD is a debug panel, not the final UI. Click **canvas on**, then **ring center** to draw a ring that screen capture can't see. Stop with `Ctrl+C`. If port 1420 is busy, stop the old Vite/Node process first.

Automated checks: set `CUE_M0_CONTROL_TOKEN` (16+ chars) before launching, then run `verify\run-m0-checks.ps1` with the same variable set.

## Done
- M0 spike: capture-excluded, non-activating HUD; lazy click-through canvas drawing in physical pixels. Automated checks pass at 150% scale (see `spikes/m0-stealth/verify/RESULTS.md`).

## To do
- Finish M0: manual capture tests (OBS, Chrome sharing, snipping, Zoom/Teams), 100/125/200% scale runs, mixed-DPI.
- M1 app shell and real HUD design, hotkeys, tray.
- M2 click/hotkey step verification, M3 sidecar, M4 audio transcription, M5 LLM answers.
- M6-M8 UI grounding model (UIA first, fine-tuned Florence-2), M9 tutorial-to-overlay, M10 packaging.
