# Developing Cue

Setup, internals and the evaluation tools. For what Cue is and how to use it, see the [README](README.md). Code conventions are in [CLAUDE.md](CLAUDE.md); how to test a change is in [AGENTS.md](AGENTS.md).

## Build and run
Needs Windows 10 2004+/11, Rust, Node 22+, pnpm, WebView2.

```powershell
pnpm install
pnpm tauri dev      # first build takes a few minutes; later ones ~15 s
```

The HUD appears top-center as a small pill. Everything is a button on it (quiet until you hover): the dot starts/stops listening, the speech-bubble asks a question, the chevron shows the answer, and the sliders icon opens **Settings**. The card has Copy, Hide and the same buttons, scrolls with the mouse wheel, and during a tutorial the pill shows Back / Skip / Stop. Clicking the HUD never takes focus from the app you are using (only Quick Type and Settings take the keyboard, and give it back). The tray icon can show/hide the HUD, start/stop listening, open Settings, start/stop a tutorial and quit. If port 1420 is busy, stop the old Vite/Node process.

One shortcut, because you should not have to remember more:

| Hotkey | Action |
|---|---|
| `Ctrl+Space` | Hide or show the HUD (works while it is hidden; empty `hud_toggle` in settings.json unbinds it) |

Ask by voice is a gesture, not a chord: hold right `Ctrl` + right `Alt` for a quarter of a second, speak, let go (`settings.voice_ask`, default on, switch in Settings; the left keys and AltGr, which is left Ctrl + right Alt, do nothing). It is detected by polling those two modifier keys (`win32/ptt.rs`), not by a keyboard hook, and no other key is read. The microphone is open only while held; `voice_start` / `voice_stop` in the sidecar (`audio/voice.py`) buffer the audio, return the text, and `voice.rs` asks it like a typed question (a "walk me through ..." question goes to the planner). `verify\run-m13-checks.ps1` runs it against a wav and a fake model server (it presses the two modifier keys, so do not type while it runs).

Anything else can be bound in `%APPDATA%\dev.cue.app\settings.json` (created on first run) by giving it a chord; an empty string means unbound: `answer_toggle` (open the card), `quick_type`, `listen_toggle`, `scroll_up`, `scroll_down`, `copy_code`, `tutor_next`, `tutor_back`, `tutor_stop`. A hotkey another app already owns is reported (amber `!` on the pill) instead of crashing.

## Tutorials
Start one from the tray (**Start tutorial: ...**). Cue draws a ring on the target, watches your real clicks and hotkeys, and advances only when you do the right thing (a click needs button down *and* up inside the ring, over the right window). Input is never blocked or recorded: the mouse hook runs for the session, the keyboard hook only during hotkey steps and only matches the expected chord. The pill shows `step/total` and the instruction.

A built-in `Notepad basics` sample ships with the app. Add your own as `*.json` files in `%APPDATA%\dev.cue.app\tutorials\` (up to 8 listed in the tray; a bad file shows an error instead of crashing):

```json
{ "version": 1, "title": "Notepad basics",
  "steps": [
    { "instruction": "Click the File menu",
      "target": { "window": { "exe": "notepad.exe" }, "rect": [5, 41, 41, 32] },
      "expect": { "kind": "click", "button": "left" } },
    { "instruction": "Press Ctrl+S to save", "expect": { "kind": "hotkey", "keys": "Ctrl+S" } }
  ] }
```
`window` targets are `[x, y, w, h]` in DIPs from the window's top-left (optional `anchor`: `top-right`, `bottom-left`, `bottom-right`, `center`), so they survive moving, resizing and DPI changes; without `window`, `rect` is absolute physical pixels. `verify\make-tutorial.ps1` builds click steps from UI Automation element names. Debug builds accept `CUE_TUTORIAL=<file>` to start one at launch. The tray list is read at startup, so restart after adding a file; unreadable files are reported by the amber `!` on the pill.

For editor completion and unknown-key warnings, add a top-level `"$schema": "../../protocol/tutorial.schema.json"` to a tutorial at `src-tauri/tutorials/`. For a file in `%APPDATA%\dev.cue.app\tutorials\`, reference the [repository schema](https://raw.githubusercontent.com/nazarli-shabnam/Cue/main/protocol/tutorial.schema.json) as the `$schema` value instead. These hints do not change app validation. The schema's `maxLength` counts Unicode characters, but the app currently counts UTF-8 bytes ([#45](https://github.com/nazarli-shabnam/Cue/issues/45)); the app also checks complete hotkey chords.

## Sidecar
A Python process (`ml-sidecar/`) that Rust launches under a Job Object (it dies with the app) and talks to over a local WebSocket: `127.0.0.1`, random port, and a per-launch token that is passed on stdin, never on the command line. If it is missing or crashes, the app keeps working, the pill shows `!`, and it is restarted with backoff. Messages are defined in `protocol/messages.schema.json`; edit that first, then run `protocol\gen.ps1` to regenerate `src/shared/protocol.ts` and `ml-sidecar/cue_sidecar/protocol.py`.
```powershell
uv venv --python 3.12 ml-sidecar\.venv
uv pip install --python ml-sidecar\.venv\Scripts\python.exe -r ml-sidecar\requirements-dev.txt   # pinned; requirements.txt is the run-time subset
ml-sidecar\.venv\Scripts\python.exe -m pytest ml-sidecar                  # sidecar tests
powershell -File ml-sidecar\build.ps1                                      # packaged build (PyInstaller --onedir), prints size and cold start
powershell -File protocol\gen.ps1 -Check                                   # fails if generated types are stale
```
Dependencies are pinned: edit `ml-sidecar\requirements.in` (run time) or `requirements-dev.in` (tests, protocol generator, packaging), then recompile with the `uv pip compile` command written at the top of the matching `.txt`. Model downloads are pinned to a revision and a SHA-256 in `eval/pins.py`. Debug builds run the sidecar from `ml-sidecar\.venv`, even when a (possibly stale) `cue-sidecar\cue-sidecar.exe` sits next to `cue.exe`; set `CUE_SIDECAR_PACKAGED=1` to run that bundle instead (the `-Packaged` live checks do). Release builds only run the bundle. `CUE_SIDECAR_PROBE=<n>` (debug only) logs ping round-trip percentiles.

### Cursor companion
A small guide rests beside your cursor. During a walkthrough it flies to the control, draws its border when the control is large and hovers over it when it is small, with the instruction in a bubble next to it. Turn it off in Settings (or from the tray). It never takes focus or clicks, and screen capture does not see it.

Outside a walkthrough the guide is a comet (head, three tails, soft glow) in its own small click-through window. Rust moves that window with the cursor and sends the cursor position; the page (`src/companion/`) does the smoothing and drawing. Settings, under the companion switch: color (pink, green, blue, yellow), size (8 to 22), motion (Balanced = 30 updates a second, Smooth = 60; defaults: green, 13, Balanced), saved in `settings.json` as `companion_look` and applied live. The comet shows a state: ripples while Cue is listening, a spinner while an answer is being written. Cue has no spoken output, so the "speaking" state exists in the page but is never used.

It animates only while it moves or shows a state, and the page stops redrawing once the tail has settled, so it costs about nothing when the mouse is still. Moving the mouse costs more than a bare orb, since Windows has to recomposite a transparent window on every move; fewer updates and more smoothing lower that cost.

### Local models (Ollama)
With the Ollama provider (or a custom address on this computer), Settings > Advanced shows the model as a dropdown of the models you have downloaded (read from your local Ollama, `/api/tags`). A model that is probably too big for your memory gets a warning. If you have none, Cue suggests a few small ones based on your memory and CPU cores (read locally, never sent anywhere) with a button that copies the `ollama pull` command. Cue never downloads models itself.

When you choose a local Ollama (saving the provider, opening the list, or asking a question), Cue starts `ollama serve` hidden if Ollama is installed but not running, and waits a few seconds for it. Cue stops that server when it exits, but only one it started itself: an Ollama you were already running is left alone. If Ollama is not installed, or does not start, the panel and the answer card say so, and the panel has a Refresh button.

### Walkthroughs
Type `walk me through saving a file` (or `show me how to ...`, `guide me through ...`) in Quick Type while the app you need help with is in front, or press **Walk me through it** under any answer. Cue asks your model for up to 10 click and hotkey steps, then draws the ring step by step like any other tutorial. If a control cannot be found the pill offers **Re-plan**. The model is sent the app's name and the labels of its buttons and menus, never window titles, tab or file names, text fields or screenshots; for web browsers only the app name is sent. `verify\run-m11-checks.ps1` exercises the whole flow against a fake model server.

### Build the installer from a clean clone
The grounding models are not in git (except the 2 MB icon ranker under `assets/icon-ranker/`). `models/` is filled by one command, which downloads CLIP, copies the ranker and exports the icon detector to ONNX in a throwaway CPU-torch environment (needs `uv`; skip it with `--skip-detector` if you only want the rest):
```powershell
uv pip install --python ml-sidecar\.venv\Scripts\python.exe -r eval\requirements.txt
ml-sidecar\.venv\Scripts\python.exe -m eval.fetch_models
powershell -File verify\build-installer.ps1      # PyInstaller sidecar + Tauri NSIS installer; prints path, size, sha256
```
The installer is per-user (no admin), unsigned (Windows SmartScreen will warn), and needs the WebView2 runtime that Windows 10/11 already include. Third-party licence texts ship in `licenses\` next to the app; see `NOTICE`.

## Answers
Open the card (the chevron on the pill) and Cue asks the model about the newest finished line from **Remote**; **Quick Type** (the speech-bubble button) asks whatever you type. The last few transcript lines go along as context, and the answer streams into the card as short bullets and, when needed, one code block. A newer question cancels the older one.

**Choosing the AI:** open **Settings** (the sliders icon; it opens by itself on first run), pick a provider and paste your API key. Google Gemini, OpenAI, OpenRouter, Groq and Ollama (Local, no key needed) are built in: Cue fills in the address and a sensible default model. **Test** makes one tiny request and tells you whether it works. Under **Advanced** you can change the model; choose **Custom** to point at any other OpenAI-compatible service. The key is stored in Windows Credential Manager (never in a file, the command line or a log) and is never shown again.

**Privacy:** the text of your question and the last few transcript lines are sent to the endpoint you configured, only when an answer is requested. Audio never leaves your machine. Nothing is stored by Cue.

## Live transcription
The dot on the pill (or the tray item **Start / stop listening**) starts and stops it; it is off by default. Your microphone is labelled **Me** and what the speakers play (WASAPI loopback) is labelled **Remote**; the pill shows the latest line and the card shows the last few. A mic line that is only the speakers' sound re-heard by the mic is dropped. Speech is recognised on this machine by Moonshine (English, small streaming model, about 140 MB, downloaded on first use). Audio is never written to disk; only text reaches the app, and the transcript is cleared when you start a new session.

Debug builds can play a wav file instead of the devices: `CUE_AUDIO_FILE=<wav>` with `CUE_AUTOLISTEN=1` (and `CUE_AUDIO_CHANNEL=me|remote`).

## Eval
`eval/` measures how well a method finds a UI element from an instruction (click-in-box accuracy and CPU latency) before any model is trained. Datasets are for evaluation only and are never committed (`eval/data/` and `models/` are git-ignored).
```powershell
uv pip install --python ml-sidecar\.venv\Scripts\python.exe -r eval\requirements.txt        # eval-only dependencies (ONNX Runtime, tokenizers, pillow)
powershell -STA -NoProfile -ExecutionPolicy Bypass -File eval\collect.ps1             # builds eval\data\dev from Notepad + Settings (opens and closes its own windows)
ml-sidecar\.venv\Scripts\python.exe -m eval.fetch_florence                          # one-time download of Florence-2-base INT8 ONNX (MIT) into models\r
ml-sidecar\.venv\Scripts\python.exe -m eval.run --method uia --data eval\data\dev     # --method uia|ocr|icons|hybrid|florence, --only icon, --exclude <json>, --limit N (evenly spaced), --out <file.md>
ml-sidecar\.venv\Scripts\python.exe -m pytest eval ml-sidecar                       # unit tests
powershell -STA -NoProfile -ExecutionPolicy Bypass -File verify\run-m6-checks.ps1     # Rust UI Automation module vs a real Notepad window (embedded debug build, like M2)
```
Icon-only targets (OmniParser `icon_detect_v3`, MIT, exported to ONNX; CLIP ViT-B/32, MIT, for ranking): export once with `notebooks\export_icon_detect_v3.py` (needs CPU `torch`, only for this step; the same code is in `notebooks\export_icon_detect_v3.ipynb` for Colab) into `models\icon-detect-v3`, fetch CLIP with `python -m eval.fetch_clip`, then `python -m eval.detect_recall --data eval\data\screenspot --only icon --sizes 640` (proposal recall and latency) and `python -m eval.run --method icons --only icon --data eval\data\screenspot` (accuracy; also prints how often a kept candidate was correct).
`--method hybrid` runs the staged pipeline (OCR text match first, then icon detector + `eval/methods/rules.py`: window caption buttons, OCR snapping, back arrow; `CUE_HYBRID_CLIP=1` adds a CLIP fallback) and prints per-rule coverage and stage timings.
Window-crop benchmark (Cue's real input: the target window's visible frame plus a tutorial-style instruction): `powershell -STA -NoProfile -ExecutionPolicy Bypass -File eval\collect_bench.ps1` captures Notepad, Calculator, Paint and a few Settings pages (it refuses to run if one is already open; look at every shot before use, `-Only <state>` recaptures one), then `python -m eval.build_bench` writes `eval\data\wc-bench\items.jsonl` and `python -m eval.run --method uia|ocr|icons|hybrid --data eval\data\wc-bench` scores it by app and kind (text or icon).

Icon ranker (M8b): `eval\harvest.ps1` captures clean fresh windows of Notepad, Paint, Calculator (and Explorer/Edge/Chrome when none is open) with their UI Automation names, `python -m eval.pack_harvest` packs control crops, `notebooks/train_icon_ranker.ipynb` (or `.py`) trains two small adapters on frozen CLIP using that harvest and Widget Captioning (CC BY 4.0, see `NOTICE`) and writes `ranker.npz`; put it in `models/icon-ranker/` and run `--method hybrid` with `CUE_HYBRID_RANKER=1`. With `CUE_HYBRID_ROUTE=1` an instruction that names a glyph (close, back, icon ...) skips OCR: detector, window-control/toolbar rules, then the ranker when its top-1/top-2 margin is at least `CUE_RANK_MARGIN` (0.02); otherwise OCR and the usual rules run, so a wrong route costs time, not accuracy. `CUE_DETECT_SIZE=512` is the faster detector input. The notebook trains on all Widget Captioning widgets (Rico only by default; the harvest is optional).
Optional unbiased benchmark: download the desktop and web parts of the Apache-2.0 ScreenSpot copy (`Voxel51/ScreenSpot` on Hugging Face, `data/pc_*`, `data/web_*`, `samples.json`) into `eval\data\screenspot`, then `python -m eval.import_screenspot` and run `eval.run --data eval\data\screenspot`. It is used for evaluation only, never for training.
Tuning knobs: `CUE_OCR_THREADS`, `CUE_OCR_MAX_SIDE`, `CUE_FLORENCE_SIZE`, `CUE_FLORENCE_VISION=fp32`, `CUE_FLORENCE_THREADS`.
`collect.ps1` refuses to run while a Notepad or Settings window is already open, because it screenshots and closes the windows it opens.

## Done
- **M13** ask by voice: hold right Ctrl + right Alt, speak, release; the text goes to the answer or the walkthrough planner.
- **M12** cursor companion: a comet beside the real cursor, which also becomes the walkthrough guide on the click-through canvas.
- **M11** walkthrough planner: "walk me through ..." asks the model for click and hotkey steps from the front app's control labels, then runs them as a tutorial.
- **M10** installer: per-user NSIS setup with the packaged sidecar, runtime weights and licence texts.
- **M6-M9** UI grounding and tutorial overlay: UI Automation first, else OCR + icon detector + CLIP ranker (Florence-2 was evaluated and is not shipped); a tutorial step can target a control by name (`find`) and the ring follows a moved window.
- **M5** LLM answers: streaming bullets/code in the card from any OpenAI-compatible endpoint, key in Credential Manager, newest question wins. 11 live checks pass against a local fake model server (first bullets about 300 ms after asking with an instant server).
- **M4** live transcription: mic ("Me") and speakers ("Remote") through Moonshine, echo gate, transcript on the pill and card. 11 live checks pass (about 100 MB private memory, 3-4% of a core idle, about 20-30% of a core on continuous speech).
- **M3** sidecar skeleton: authenticated local WebSocket, schema-first protocol, cancel-older requests, Job Object lifetime, supervised restart, PyInstaller `--onedir` build.
- **M0** spike (`spikes/m0-stealth`): capture-excluded, non-activating HUD; click-through canvas; physical-pixel accuracy.
- **M2** step verification: tutorials with click/hotkey steps, global hooks that never swallow input, window-relative targets, ring/badge overlay. 15 live checks pass (p95 hook-to-ring about 1-2 ms in a debug build).
- **M1** shell: pill/card HUD, hotkeys (always-on + card-only), Quick Type with focus restore, tray, settings, lazy Tutor canvas, re-assert on display change. 11 unit tests and 12 live checks pass.

## To do
- Manual checks: OBS, Zoom/Teams, other display scales, mixed-DPI, sleep/resume, monitor plug/unplug, 3 repeat RAM runs on a release build.
