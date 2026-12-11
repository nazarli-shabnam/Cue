# Agent and contributor guide

Read [CLAUDE.md](CLAUDE.md) first for the architecture, rules and the debug-only environment variables. This file covers how to verify a change before you propose it.

## Test what you changed
| You changed | Run |
|---|---|
| Rust in `src-tauri` | `cd src-tauri; cargo test --lib` |
| TypeScript / React in `src` | `pnpm typecheck` |
| `protocol/*.schema.json` | edit the schema first, then `protocol\gen.ps1`; check with `protocol\gen.ps1 -Check` |
| Python in `ml-sidecar` | `ml-sidecar\.venv\Scripts\python.exe -m pytest ml-sidecar` |
| `eval/` | `ml-sidecar\.venv\Scripts\python.exe -m pytest eval` |

## Live checks
Unit tests do not cover windows, hooks, audio or the sidecar. When you touch those, run the matching script in `verify\` with `powershell -STA -NoProfile -ExecutionPolicy Bypass -File verify\<script>`:

| Area | Script |
|---|---|
| HUD, hotkeys, tray | `run-m1-checks.ps1` |
| Tutor, hooks, step verification | `run-m2-checks.ps1` |
| Sidecar lifecycle | `run-m3-checks.ps1` |
| Audio / transcription | `run-m4-checks.ps1` |
| Answers, provider settings | `run-m5-checks.ps1`, `run-m5b-checks.ps1`, `run-m55-checks.ps1` |
| UI Automation | `run-m6-checks.ps1` |
| Grounding | `run-m8c-checks.ps1`, `run-m8c-tutor-checks.ps1` |
| Walkthrough planner | `run-m11-checks.ps1` |
| Cursor companion | `run-m12-checks.ps1` |

Most need the embedded debug build first: `pnpm exec vite build; cd src-tauri; cargo build --features tauri/custom-protocol`. Each script's header says what else it needs. For UI changes also run `verify\shoot-hud.ps1` and look at the screenshots.

The checks send real mouse and keyboard input, so leave the desktop alone while they run. They open their own Notepad and refuse to run if one is already open; they use a throwaway config folder, never your settings; some refuse to run if a real API key is stored. Do not kill `node` processes (it can end an agent session).

## Before you open a pull request
- Model or grounding changes: report accuracy and CPU latency from `eval/`.
- Say which checks you ran. Report failures as they are; never claim a check you did not run.
- Check every screenshot for personal content before committing it.
- Keep machine specs, local paths and personal details out of commits and PR text. `docs/` is private and gitignored.
