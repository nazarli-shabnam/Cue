# Cue — Dual-Mode Stealth Copilot & Visual UI Tutor

## Vision
Lightweight Windows desktop AI assistant:
1. **Stealth Copilot:** capture-invisible, non-focus-stealing HUD that transcribes live audio (mic = "Me", system loopback = "Remote") and gives instant answers/code.
2. **Visual Tutor:** cursor-following badge + click-through overlay drawing target rings/arrows; verifies the user's click inside the target `[x1,y1,x2,y2]` and auto-advances multi-step tutorials. Priority 1 = step verification. Priority 2 = tutorial URL -> live overlay.

Design rationale, milestones, plans and test results live in local-only `docs/` (gitignored, never published).

## Architecture
Topology: `React <-(Tauri commands/events)-> Rust <-(WebSocket)-> Python sidecar`. **The webview never connects to the sidecar.**

- **`/src-tauri` (Rust + Tauri v2) — hub:** windows (`hud`, lazy per-monitor `canvas`), hotkeys (`Ctrl+Shift+Space` card, `Ctrl+Shift+K` Quick Type), sidecar lifecycle (Job Object, `KILL_ON_JOB_CLOSE`), screenshot capture, tutor state + hit-testing (`tutor.rs` pure logic, `runner.rs` session/consumer thread, `tutorials.rs` loading).
- **`/src` (React + TS + Tailwind):** HUD (Transcript / Hints / Tutor card) and SVG canvas renderer. Renderer only; no verification logic.
- **`/ml-sidecar` (Python):** WS on `127.0.0.1`, **ephemeral port + per-launch token** from Rust; binary frames for images/audio.
  - Ear: Silero VAD -> `moonshine-voice` (primary, English), `faster-whisper` fallback; echo-gate mic vs loopback.
  - Eyes: UIA first (Rust), else Florence-2-base ONNX INT8. Qwen2.5-VL-3B = v2 optional.
  - Brain: one OpenAI-compatible client, configurable `base_url` (cloud default, Ollama opt-in). Planner emits schema-validated step JSON.
- **`/protocol`:** `*.schema.json` is the single source of truth; generate TS + Pydantic types. Edit schema first.
- **`/notebooks`:** Colab fine-tune/export. **`/eval`:** grounding harness (click-in-bbox accuracy + CPU latency), audio WER set.

## Rules
- Windows 10 2004+/11 native only (no WSL/Docker). Use Tauri v2 APIs.
- All `windows`-crate FFI lives in `src-tauri/src/win32/` (`stealth`, `hooks`, `capture`, `dpi`, `uia`) and nowhere else.
- Re-assert `WDA_EXCLUDEFROMCAPTURE` + TOPMOST on show/restore/display change. Exclude both `hud` and `canvas` from capture.
- HUD flags: `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`, `MA_NOACTIVATE`, show without activation. The HUD is clickable (buttons, wheel) but must never take focus: only Quick Type and Settings (`Phase::QuickType`/`Phase::Settings`, `windows::set_interactive`) become focusable, and they restore the previous foreground window. Never use a native `<select>`/popup in the HUD (it opens a separate window that is not capture-excluded); draw dropdowns in the DOM.
- Low-level hooks run on a dedicated thread; callbacks only enqueue and always `CallNextHookEx`. Never log keystrokes; match only the expected chord.
- **Coordinates:** canonical = physical px, Per-Monitor-V2. Model I/O = normalized [0,1] + monitor id. Never pass CSS px across a boundary.
- ML: runtime on CPU via ONNX Runtime / CTranslate2, lazy-loaded; no PyTorch at runtime. Never train on ScreenSpot (eval only). Every model change reports accuracy and CPU latency from `/eval`.
- Privacy: API keys in Windows Credential Manager; no screenshots/audio persisted unless user opts in.
- Sidecar requests carry an `id`; a newer request of the same kind cancels the older.
- Package the sidecar early (PyInstaller `--onedir`); do not leave packaging to the end.

- **tao rewrites window styles.** Any Tauri/tao call that changes a window flag (show/hide, `set_focusable`, `set_ignore_cursor_events`) makes tao rewrite the whole style and can hide the window or wipe our Win32 flags. Keep tao's flags truthful (`focusable`, `content_protected`, tao `show()`), and apply `win32::stealth` flags LAST, after every such call.
- Never build/destroy windows from a main-thread callback (deadlocks on Windows); use `tauri::async_runtime::spawn`. `HWND` is `!Send`: carry it as an integer.
- Hooks (`win32/hooks.rs`): the mouse hook lives for a session, the keyboard hook only during a hotkey step and compares only the expected chord (never stores/logs other keys). Callbacks do no work beyond enqueue; hit-testing runs on the consumer thread. Log nothing slow before the ring is emitted (stderr costs ms).
- HUD state (`hud.rs`) is Rust-owned; the webview renders it. Hotkeys: only `Ctrl+Shift+Space` and `Ctrl+Shift+K` are bound by default; every other action is a HUD button (`ctl::hud_action`) and can optionally get a chord in settings.json (empty = unbound). Scroll/copy chords are claimed only while the card is open. No global `Esc`.

## Commands
- Run: `pnpm install && pnpm tauri dev`. Typecheck: `pnpm typecheck`. Unit tests: `cd src-tauri && cargo test --lib`.
- Tutor checks (embedded debug build, starts cue itself): `pnpm exec vite build; cd src-tauri; cargo build --features tauri/custom-protocol`, then `powershell -STA -NoProfile -ExecutionPolicy Bypass -File verify\run-m2-checks.ps1`. Debug-only `CUE_TUTORIAL=<file>` starts a tutorial at launch.
- Live checks (app running): `powershell -STA -NoProfile -ExecutionPolicy Bypass -File verify\run-m1-checks.ps1`. RAM: `verify\measure-ram.ps1`.
- Debug-only: `CUE_UNPROTECTED=1` disables capture protection so screenshots can be taken.
- Sidecar: `uv venv --python 3.12 ml-sidecar\.venv`, `uv pip install --python ml-sidecar\.venv\Scripts\python.exe -r ml-sidecar\requirements.txt`; tests `ml-sidecar\.venv\Scripts\python.exe -m pytest ml-sidecar`; package `powershell -File ml-sidecar\build.ps1`; live checks `verify\run-m3-checks.ps1 [-Packaged]` (same embedded build as M2). After editing `protocol/messages.schema.json` run `protocol\gen.ps1` (CI-style: `-Check`). Debug-only `CUE_SIDECAR_PROBE=<n>`.
- Audio (M4): capture + ASR live in the sidecar (`audio/`: `capture` pyaudiowpatch or wav source, `engine` Moonshine tiny-streaming with built-in VAD, `gate` echo gate, `pipeline` one worker thread feeding both channel streams). The sidecar pushes `event` frames (`transcript`, `audio_status`); `ctl::audio_event` applies them to `HudState` (`apply_line`, `apply_audio`). Never log transcript text (debug logs carry channel and timing only). `listen_start` accepts `file` only when the sidecar has `CUE_SIDECAR_DEBUG=1` (debug builds). Live checks: `verify\run-m4-checks.ps1 [-Packaged]`. In PowerShell helpers return arrays without `, $out` or `Where-Object` filters silently pass everything.
- Answers (M5): `ctl::ask` builds the request (question + `HudState.lines` context + `settings.llm`), the sidecar `brain/` streams an OpenAI-compatible chat (`httpx`, hand-rolled SSE) and pushes `answer` events parsed by `answer_format` into bullets/code; `HudState::begin_answer/apply_answer` ignore stale request ids. The API key lives only in Credential Manager (`win32/cred.rs`, target `Cue/llm-api-key`) and travels in the `answer` request over the local socket: never log it or the answer/question text (debug logs carry ids, timing and fixed error messages). Debug-only env: `CUE_LLM_BASE_URL`, `CUE_API_KEY`, `CUE_AUTOASK`. Live checks: `verify\run-m5-checks.ps1 [-Packaged]` (fake server `ml-sidecar/tests/fake_llm.py`), `verify\run-m5b-checks.ps1` (key flow; refuses to run if a real `Cue/llm-api-key` exists), `verify\shoot-hud.ps1` (HUD screenshots with `CUE_UNPROTECTED=1`; look at them after UI changes). Debug-only `CUE_SET_KEY_FROM_CLIPBOARD`, `CUE_REMOVE_KEY`.
- Sidecar supervisor (`sidecar.rs`): token goes over stdin, never argv/env/logs; child lives in a Job Object (`win32/job.rs`); dev venv's `python.exe` is a launcher that spawns the real interpreter, so process checks look at the whole subtree. Eval (M6): `eval/` (`metrics`, `data`, `run`, `methods/{uia,florence}`); `ml-sidecar\.venv\Scripts\python.exe -m eval.run --method uia|florence --data eval\data\dev`; dev set via `eval\collect.ps1`; Florence weights via `python -m eval.fetch_florence` into `models/` (gitignored). `win32/uia.rs` lists UIA elements (physical px), `uia_match.rs` ranks them (pure, tested); live check `verify\run-m6-checks.ps1`, debug-only `CUE_UIA_PROBE=<exe>|<instruction>`. Icon path: `methods/detect.py` (icon_detect_v3 ONNX, numpy decode/NMS), `methods/clip.py` (CLIP ranking), `methods/icons.py`; export with `notebooks/export_icon_detect_v3.py` (torch only for that step), `eval.fetch_clip`, probe with `eval.detect_recall`. Only MIT weights (icon_detect_v3, CLIP); never the AGPL `icon_detect`. `methods/rules.py` (pure icon rules) and `methods/hybrid.py` (OCR then detector + rules); freeze rules before a benchmark run and keep tuned-on items out with `--exclude`. Window-crop benchmark (test only, never trained on): `eval\collect_bench.ps1` (+ `collect_lib.ps1`) -> `eval\build_bench.py` -> `eval\data\wc-bench`; review every capture for personal content. Collectors and checks must never touch windows that were already open.

## Docs policy
- Everything under `docs/` is gitignored: design docs, plans, `docs/results/` (test results), machine specs and budgets. Never commit it, and never put hardware specs, usernames or local paths in tracked files, commit messages or PR text.
- Tracked docs are only `README.md` and this file. Results files (`*RESULTS.md`) are ignored by pattern.
- The repo will go public. Write every tracked file, commit and PR as if public: nothing a user wouldn't need (no machine specs, personal email, local paths, internal notes). Commits use the GitHub noreply email.

- Settings/providers (M5.5): `llm_presets.rs` owns the provider list (id, label, base_url, default model, needs_key); `settings.llm` is `{provider, base_url (custom only), model (override)}` and `Llm::resolve()` is the single place that turns it into a request target (old files without `provider` keep working). The panel talks to Rust only through `llm_get`/`llm_save`/`key_save`/`key_remove`/`llm_test`; the key never goes to the webview. First run opens the panel (debug builds only with `CUE_FIRST_RUN_PANEL=1`). Debug-only `CUE_CONFIG_DIR` points the app at a throwaway config folder: live checks must use it so they never read or write the real settings.json. Live checks: `verify\run-m55-checks.ps1` (real mouse clicks found via UI Automation aria-labels, focus-steal checks; refuses to run if a real `Cue/llm-api-key` exists).
