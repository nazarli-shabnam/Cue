# M0 Results (i5-1335U, 8 GB, Windows 11 build 26300, 1920x1080 physical @ 150 %, WebView2 157, Tauri 2.12.7, windows-rs 0.62)

## Automated (run-m0-checks.ps1, 2026-11-18)
| Check | Result | Detail |
|---|---|---|
| Invisible to GDI capture (BitBlt+CAPTUREBLT) | PASS | magenta px: protected = 0, unprotected = 4736. Works with transparent WebView2 canvas. |
| Ring accuracy +/-2 px | PASS at 150 % | edge error L/T/R/B = 0/0/0/0 px. 100/125/200 %: **pending** (change Windows scale, rerun). |
| HUD click does not steal focus | PASS | foreground stayed on test window A after clicking the HUD. |
| Canvas click-through | **NOT PROVEN in M0** | The test windows were created after the canvas, so they sat above it and the click would have reached them anyway. Re-verified properly in M1 (`verify/run-m1-checks.ps1`: overlay forced above the test window, z-order asserted): PASS for the HUD and the Tutor canvas. |
| Flags survive hide/show | PASS | affinity 17 (WDA_EXCLUDEFROMCAPTURE), NOACTIVATE, TOOLWINDOW, TOPMOST all set. |
| Per-Monitor-V2 awareness | PASS | `per_monitor_v2 = true`. |

Deviations from the plan: Notepad replaced by two WinForms test windows (topmost) for reproducibility. Typing-in-Notepad stays a manual check below.

## RAM (private working set summed over cue-m0 + WebView2 children, `GetProcessMemoryInfo`)
| State | MB | Notes |
|---|---|---|
| HUD only | 15.1 | measured 10 s after canvas destroyed |
| HUD + canvas | 73.4 | 1 canvas (1 monitor), vanilla TS page |
| after canvas destroyed | 53.6 | does not fully return: WebView2 keeps cached memory |

**Provisional.** Single runs, vanilla TS (no React/Tailwind), working-set trimming makes idle numbers noisy. Re-measure at M1 with React and with 3 repeats from a fresh process. Both are below the 120 MB stretch budget so far. An earlier run used the `WorkingSetPrivate` perf counter, which was found unreliable (0.4 MB for a process with 18.8 MB working set) and discarded.

## Build times (this machine)
Cold `cargo build` (debug) 218 s; incremental after a code change 52 s. Informs the `lld` / job-limit setup in M1.

## Manual matrix (pending, run with `pnpm exec vite` + `cue-m0.exe` running; click HUD "canvas on" then "ring center")
| Capture path | Visible in capture? | Result |
|---|---|---|
| OBS display capture | | |
| OBS window capture (of another app) | | |
| Chrome getDisplayMedia, entire screen (`http://127.0.0.1:1420/verify/getdisplaymedia.html`) | | |
| Chrome getDisplayMedia, window | | |
| Win+Shift+S snip | | |
| Win+PrintScreen | | |
| Xbox Game Bar capture | | |
| Zoom or Teams screen share (if available) | | |
| focus-log page, 0 blur/visibilitychange events (`http://127.0.0.1:1420/verify/focus-log.html`) | | |
| Typing in Notepad uninterrupted while clicking HUD | | |

### User-reported manual results (2026-11-19, single informal pass)
- Screen share/capture: ring visible on the live screen only; **not visible in the shared picture**. Tools used: **Win+Shift+S snip: PASS**, **Chrome Google Meet screen share: PASS**. OBS, Win+PrintScreen, Game Bar and Zoom/Teams were not tested.
- Mixed-DPI: skipped by decision (no second monitor); stays UNVERIFIED and does not block M1.
- Typing in Notepad while clicking the HUD: "generally not interrupted" (soft pass; not measured, no keystroke-loss count).
- Debug HUD buttons other than "canvas on" / "ring center" show little visible effect (expected: they only change flags or print info). Not a defect; the real HUD comes in M1.

## Scale matrix
| Scale | Ring accuracy | Notes |
|---|---|---|
| 100 % | pending | |
| 125 % | pending | |
| 150 % | PASS (0 px) | |
| 200 % | pending | |
| Mixed-DPI (2 monitors) | UNVERIFIED | only one monitor available |

## Harness incident
The first guarded-click-less runs of the script sent a few synthetic clicks while the test windows sat below a maximized Chrome window, so some landed on the user's browser. Fixed: test windows are topmost, and every click is skipped unless the window under the cursor is the intended one.
