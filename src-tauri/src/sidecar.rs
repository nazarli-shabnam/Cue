//! Python sidecar supervisor: launches it under a Job Object, authenticates over a local WebSocket, health-pings,
//! and restarts with backoff. The app works without it; a failure only shows up as a HUD warning.
//! The webview never talks to the sidecar: other Rust modules use `Handle::request`.
use crate::win32::job::Job;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;

const START_TIMEOUT: Duration = Duration::from_secs(20);
const HEARTBEAT: Duration = Duration::from_secs(5);
const HEARTBEAT_DEADLINE: Duration = Duration::from_secs(3);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    Result(Value),
    Error(String),
    /// A newer request of the same kind replaced this one.
    Cancelled,
}

#[derive(Deserialize, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Incoming {
    HelloOk,
    Result { id: String, payload: Option<Value> },
    Error { id: String, message: String },
    Cancelled { id: String },
    Event { kind: String, payload: Value },
}

struct Call {
    kind: String,
    payload: Value,
    reply: oneshot::Sender<Reply>,
}

/// Cloneable handle kept in Tauri state.
#[derive(Clone)]
pub struct Handle {
    tx: mpsc::UnboundedSender<Call>,
}

impl Handle {
    pub async fn request(&self, kind: &str, payload: Value) -> Reply {
        let (reply, rx) = oneshot::channel();
        if self.tx.send(Call { kind: kind.into(), payload, reply }).is_err() {
            return Reply::Error("sidecar supervisor stopped".into());
        }
        rx.await.unwrap_or_else(|_| Reply::Error("sidecar connection lost".into()))
    }
}

/// 1, 2, 4, 8, 16, then 30 seconds.
pub fn backoff(attempt: u32) -> Duration {
    Duration::from_secs([1, 2, 4, 8, 16, 30][attempt.min(5) as usize])
}

/// A sidecar that stayed up this long counts as healthy again: the next restart starts from the shortest wait.
const STABLE_AFTER: Duration = Duration::from_secs(30);

/// The backoff attempt for the restart that follows a sidecar going down. `ran` is how long it served after its handshake
/// (`None` if it never got that far). Only a long enough run resets the count, so a sidecar that handshakes and then
/// crashes (a model load failure, say) keeps backing off instead of restarting every second.
fn restart_attempt(attempt: u32, ran: Option<Duration>) -> u32 {
    if ran.is_some_and(|r| r >= STABLE_AFTER) { 0 } else { attempt }
}

fn token() -> String {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).expect("OS randomness");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[derive(Debug, PartialEq)]
enum Source {
    Packaged,
    Venv,
}

/// Which sidecar to run. A debug build runs the working tree's venv, so a stale bundle left beside the exe cannot shadow
/// it; `CUE_SIDECAR_PACKAGED=1` (the `-Packaged` live checks) asks for the bundle. A release build only has the bundle.
fn pick(debug: bool, want_packaged: bool, packaged: bool, venv: bool) -> Option<Source> {
    if debug && venv && !want_packaged {
        Some(Source::Venv)
    } else if packaged {
        Some(Source::Packaged)
    } else if debug && venv {
        Some(Source::Venv)
    } else {
        None
    }
}

fn command() -> Result<Command, String> {
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf()));
    let packaged: Option<PathBuf> = exe_dir.map(|d| d.join("cue-sidecar").join("cue-sidecar.exe")).filter(|p| p.is_file());
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("ml-sidecar");
    let py = dir.join(".venv").join("Scripts").join("python.exe");
    let debug = cfg!(debug_assertions);
    let want_packaged = debug && std::env::var("CUE_SIDECAR_PACKAGED").as_deref() == Ok("1");
    match pick(debug, want_packaged, packaged.is_some(), debug && py.is_file()) {
        Some(Source::Packaged) => {
            let p = packaged.expect("picked only when present");
            let mut c = Command::new(&p);
            c.current_dir(p.parent().unwrap());
            Ok(c)
        }
        Some(Source::Venv) => {
            let mut c = Command::new(py);
            c.args(["-m", "cue_sidecar"]).current_dir(dir);
            Ok(c)
        }
        None => Err("sidecar not found (build it, see README)".into()),
    }
}

struct Running {
    ws: tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    /// Held so the child sees EOF on stdin only when we are gone; kill_on_drop covers a restart.
    _child: tokio::process::Child,
    _stdin: tokio::process::ChildStdin,
}

/// The last lines the sidecar wrote to stderr. Only read to name the kind of a startup failure; never logged or shown whole.
type Recent = Arc<Mutex<VecDeque<String>>>;
const STDERR_KEEP: usize = 20;
const STDERR_LINE_MAX: usize = 300;

/// Keep reading the sidecar's stderr for as long as it runs: an unread or closed pipe would block or break the child. Lines are
/// read as bytes and converted lossily, because Python on Windows writes stderr in the system code page, and one line that is
/// not UTF-8 must not end the reading.
async fn drain_stderr<R: AsyncRead + Unpin>(stderr: R, recent: Recent) {
    let mut reader = BufReader::new(stderr);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let line = String::from_utf8_lossy(&buf);
                let mut q = recent.lock().unwrap();
                if q.len() == STDERR_KEEP {
                    q.pop_front();
                }
                q.push_back(line.trim_end().chars().take(STDERR_LINE_MAX).collect());
            }
        }
    }
}

/// The exception class on a line like `ModuleNotFoundError: No module named 'x'` (the last line of a Python traceback), and
/// nothing else of it: the message may hold paths or data. Dotted names give their last part.
fn error_kind(line: &str) -> Option<&str> {
    let head = line.trim().split(':').next()?;
    let name = head.rsplit('.').next()?;
    let ident = name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    (ident && (name.ends_with("Error") || name.ends_with("Exception"))).then_some(name)
}

/// The class of the newest error line, if any.
fn last_error_kind(lines: &[String]) -> Option<&str> {
    lines.iter().rev().find_map(|l| error_kind(l))
}

async fn launch(job: &Job, token: &str) -> Result<Running, String> {
    let recent = Recent::default();
    match launch_inner(job, token, &recent).await {
        Ok(run) => Ok(run),
        Err(e) => {
            tokio::time::sleep(Duration::from_millis(150)).await; // let the stderr reader catch up with a child that just died
            let lines: Vec<String> = recent.lock().unwrap().iter().cloned().collect();
            #[cfg(debug_assertions)]
            eprintln!("[cue] sidecar startup failed with {} stderr lines", lines.len()); // counts only, never the text
            Err(match last_error_kind(&lines) {
                Some(kind) => format!("{e} ({kind})"),
                None => e,
            })
        }
    }
}

async fn launch_inner(job: &Job, token: &str, recent: &Recent) -> Result<Running, String> {
    let mut cmd = command()?;
    #[cfg(debug_assertions)]
    cmd.env("CUE_SIDECAR_DEBUG", "1"); // lets debug checks feed a wav file instead of live devices
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true).creation_flags(CREATE_NO_WINDOW);
    let mut child = cmd.spawn().map_err(|e| format!("cannot start sidecar: {e}"))?;
    if let Some(err) = child.stderr.take() {
        tauri::async_runtime::spawn(drain_stderr(err, recent.clone()));
    }
    if let Some(h) = child.raw_handle() {
        job.assign(h)?;
    }
    let mut stdin = child.stdin.take().ok_or("no sidecar stdin")?;
    stdin.write_all(format!("{token}\n").as_bytes()).await.map_err(|e| format!("sidecar stdin: {e}"))?;
    stdin.flush().await.map_err(|e| format!("sidecar stdin: {e}"))?;
    let mut lines = BufReader::new(child.stdout.take().ok_or("no sidecar stdout")?).lines();
    let first = tokio::time::timeout(START_TIMEOUT, lines.next_line())
        .await
        .map_err(|_| "sidecar did not start in time")?
        .map_err(|e| format!("sidecar stdout: {e}"))?
        .ok_or("sidecar exited before it was ready")?;
    let port = serde_json::from_str::<Value>(&first)
        .ok()
        .and_then(|v| v["port"].as_u64())
        .ok_or("sidecar sent no port")?;
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}"))
        .await
        .map_err(|e| format!("sidecar connect: {e}"))?;
    ws.send(Message::text(json!({"type": "hello", "token": token}).to_string()))
        .await
        .map_err(|e| format!("sidecar hello: {e}"))?;
    match tokio::time::timeout(START_TIMEOUT, ws.next()).await {
        Ok(Some(Ok(Message::Text(t)))) if matches!(serde_json::from_str(&t), Ok(Incoming::HelloOk)) => {}
        _ => return Err("sidecar rejected the handshake".into()),
    }
    Ok(Running { ws, _child: child, _stdin: stdin })
}

/// Serve calls and heartbeats until the connection dies or a heartbeat is missed.
async fn serve(app: &AppHandle, run: &mut Running, rx: &mut mpsc::UnboundedReceiver<Call>) -> String {
    let mut pending: HashMap<String, oneshot::Sender<Reply>> = HashMap::new();
    let (mut next_id, mut hb_id, mut hb_sent) = (0u64, None::<String>, tokio::time::Instant::now());
    let mut tick = tokio::time::interval(Duration::from_millis(500));
    let mut last_hb = tokio::time::Instant::now();
    let why = loop {
        tokio::select! {
            call = rx.recv() => {
                let Some(call) = call else { break "app is shutting down".to_string() };
                next_id += 1;
                let id = format!("r{next_id}");
                let frame = json!({"type": "request", "id": id, "kind": call.kind, "payload": call.payload});
                if run.ws.send(Message::text(frame.to_string())).await.is_err() {
                    let _ = call.reply.send(Reply::Error("sidecar connection lost".into()));
                    break "connection lost".to_string();
                }
                pending.insert(id, call.reply);
            }
            msg = run.ws.next() => {
                let text = match msg {
                    Some(Ok(Message::Text(t))) => t,
                    Some(Ok(_)) => continue,
                    _ => break "connection closed".to_string(),
                };
                let Ok(m) = serde_json::from_str::<Incoming>(&text) else { continue };
                let (id, reply) = match m {
                    Incoming::Result { id, payload } => (id, Reply::Result(payload.unwrap_or(Value::Null))),
                    Incoming::Error { id, message } => (id, Reply::Error(message)),
                    Incoming::Cancelled { id } => (id, Reply::Cancelled),
                    Incoming::HelloOk => continue,
                    Incoming::Event { kind, payload } => {
                        crate::ctl::audio_event(app, &kind, &payload);
                        continue;
                    }
                };
                if hb_id.as_deref() == Some(id.as_str()) {
                    hb_id = None;
                } else if let Some(tx) = pending.remove(&id) {
                    let _ = tx.send(reply);
                }
            }
            _ = tick.tick() => {
                if hb_id.is_some() && hb_sent.elapsed() > HEARTBEAT_DEADLINE {
                    break "sidecar stopped answering".to_string();
                }
                if hb_id.is_none() && last_hb.elapsed() >= HEARTBEAT {
                    next_id += 1;
                    let id = format!("hb{next_id}");
                    let frame = json!({"type": "request", "id": id, "kind": "ping"});
                    if run.ws.send(Message::text(frame.to_string())).await.is_err() {
                        break "connection lost".to_string();
                    }
                    (hb_id, hb_sent, last_hb) = (Some(id), tokio::time::Instant::now(), tokio::time::Instant::now());
                }
            }
        }
    };
    for (_, tx) in pending {
        let _ = tx.send(Reply::Error("sidecar connection lost".into()));
    }
    why
}

/// Start the supervisor; returns the handle to put in Tauri state.
pub fn start(app: &AppHandle) -> Handle {
    let (tx, mut rx) = mpsc::unbounded_channel::<Call>();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let job = match Job::new() {
            Ok(j) => j,
            Err(e) => return crate::ctl::set_sidecar_warning(&app, Some(format!("Sidecar disabled: {e}"))),
        };
        let mut attempt = 0u32;
        loop {
            let token = token();
            let mut ran = None;
            let failure = match launch(&job, &token).await {
                Ok(mut run) => {
                    let up_since = tokio::time::Instant::now();
                    crate::ctl::set_sidecar_warning(&app, None);
                    #[cfg(debug_assertions)]
                    eprintln!("[cue] sidecar ready");
                    #[cfg(debug_assertions)]
                    debug_probe(&app);
                    #[cfg(debug_assertions)]
                    if std::env::var_os("CUE_AUTOLISTEN").is_some() {
                        crate::ctl::listen_toggle(&app);
                    }
                    let why = serve(&app, &mut run, &mut rx).await;
                    ran = Some(up_since.elapsed());
                    why
                }
                Err(e) => e,
            };
            attempt = restart_attempt(attempt, ran);
            let wait = backoff(attempt);
            attempt += 1;
            #[cfg(debug_assertions)]
            eprintln!("[cue] sidecar down: {failure}; retry in {wait:?}");
            crate::ctl::audio_event(&app, "audio_status", &json!({"state": "stopped"})); // nothing is listening any more
            crate::ctl::set_sidecar_warning(&app, Some(format!("Sidecar unavailable: {failure}")));
            // answer callers promptly while we wait to retry
            let deadline = tokio::time::sleep(wait);
            tokio::pin!(deadline);
            loop {
                tokio::select! {
                    _ = &mut deadline => break,
                    call = rx.recv() => match call {
                        Some(c) => { let _ = c.reply.send(Reply::Error("sidecar not running".into())); }
                        None => return,
                    },
                }
            }
        }
    });
    Handle { tx }
}

/// Debug only: `CUE_SIDECAR_PROBE=<n>` sends n pings and logs round-trip percentiles, then checks cancel-older.
#[cfg(debug_assertions)]
fn debug_probe(app: &AppHandle) {
    let Some(n) = std::env::var("CUE_SIDECAR_PROBE").ok().and_then(|v| v.parse::<usize>().ok()) else { return };
    let h = app.state::<Handle>().inner().clone();
    tauri::async_runtime::spawn(async move {
        let mut us = Vec::with_capacity(n);
        for i in 0..n {
            let t = std::time::Instant::now();
            h.request("ping", json!({ "i": i })).await;
            us.push(t.elapsed().as_micros() as u64);
        }
        us.sort_unstable();
        let pct = |p: usize| us.get((us.len() * p / 100).min(us.len().saturating_sub(1))).copied().unwrap_or(0);
        eprintln!("[cue] sidecar ping rtt n={n} p50={}us p95={}us max={}us", pct(50), pct(95), us.last().copied().unwrap_or(0));
        let (slow, fast) = (h.request("echo", json!({"delay_ms": 5000})), async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            h.request("echo", json!({"delay_ms": 0})).await
        });
        let (a, b) = tokio::join!(slow, fast);
        eprintln!(
            "[cue] sidecar cancel-older {}",
            if a == Reply::Cancelled && matches!(b, Reply::Result(_)) { "ok" } else { "FAILED" }
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(s: &str) -> String {
        s.to_string()
    }

    #[test]
    fn the_error_class_is_taken_from_the_last_traceback_line_and_nothing_else() {
        let tb = vec![
            l("Traceback (most recent call last):"),
            l("  File \"C:\\Users\\someone\\app\\x.py\", line 3, in <module>"),
            l("    import websockets"),
            l("ModuleNotFoundError: No module named 'websockets' in C:\\Users\\someone"),
        ];
        assert_eq!(last_error_kind(&tb), Some("ModuleNotFoundError"));
        assert_eq!(last_error_kind(&[l("pydantic_core._pydantic_core.ValidationError: 1 validation error")]), Some("ValidationError"));
        assert_eq!(last_error_kind(&[l("ImportError")]), Some("ImportError"), "no message at all");
        assert_eq!(last_error_kind(&[l("OSError: first"), l("RuntimeError: newest"), l("loading model")]), Some("RuntimeError"), "newest error line wins, noise after it is skipped");
    }

    #[test]
    fn a_line_that_is_not_utf8_does_not_stop_the_stderr_reader() {
        let mut bytes: Vec<u8> = b"Traceback (most recent call last):\n  File \"C:\\Users\\Jos".to_vec();
        bytes.push(0xE9); // 'e acute' in the Windows code page: not valid UTF-8
        bytes.extend_from_slice(b"\\x.py\"\nImportError: boom\n");
        let recent = Recent::default();
        tauri::async_runtime::block_on(drain_stderr(&bytes[..], recent.clone()));
        let lines: Vec<String> = recent.lock().unwrap().iter().cloned().collect();
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert_eq!(last_error_kind(&lines), Some("ImportError"), "the line after the bad one was still read");
    }

    #[test]
    fn only_the_newest_lines_are_kept_and_long_ones_are_cut() {
        let text: String = (0..STDERR_KEEP + 5).map(|i| format!("line {i}\n")).collect::<String>() + &"x".repeat(STDERR_LINE_MAX * 2) + "\n";
        let recent = Recent::default();
        tauri::async_runtime::block_on(drain_stderr(text.as_bytes(), recent.clone()));
        let q = recent.lock().unwrap();
        assert_eq!(q.len(), STDERR_KEEP);
        assert_eq!(q.back().unwrap().chars().count(), STDERR_LINE_MAX);
        assert_eq!(q.front().unwrap(), "line 6");
    }

    #[test]
    fn lines_that_are_not_an_exception_name_give_nothing() {
        assert_eq!(last_error_kind(&[]), None);
        for line in ["", "INFO: started", "warning: something failed", "  File \"x.py\", line 1, in Error", "Error in C:\\x: oops", "123Error: x", "Some Error: x", "the Error"] {
            assert_eq!(error_kind(line), None, "{line:?}");
        }
    }

    #[test]
    fn backoff_grows_then_caps() {
        let s: Vec<u64> = (0..8).map(|a| backoff(a).as_secs()).collect();
        assert_eq!(s, [1, 2, 4, 8, 16, 30, 30, 30]);
    }

    #[test]
    fn a_short_run_keeps_the_backoff_growing() {
        let s = Duration::from_secs;
        assert_eq!(restart_attempt(0, Some(s(1))), 0);
        assert_eq!(restart_attempt(3, Some(s(29))), 3); // crashed soon after the handshake: no reset
        assert_eq!(restart_attempt(3, None), 3); // never got that far
    }

    #[test]
    fn a_stable_run_resets_the_backoff() {
        let s = Duration::from_secs;
        assert_eq!(restart_attempt(5, Some(s(30))), 0);
        assert_eq!(restart_attempt(5, Some(s(3600))), 0);
    }

    #[test]
    fn a_crash_looping_sidecar_reaches_the_cap() {
        // each cycle: wait for the current attempt, then count it, as the supervisor does
        let (mut attempt, mut waits) = (0u32, vec![]);
        for _ in 0..8 {
            attempt = restart_attempt(attempt, Some(Duration::from_millis(500)));
            waits.push(backoff(attempt).as_secs());
            attempt += 1;
        }
        assert_eq!(waits, [1, 2, 4, 8, 16, 30, 30, 30]);
    }

    #[test]
    fn debug_prefers_the_venv_over_a_stale_bundle_unless_asked() {
        assert_eq!(pick(true, false, true, true), Some(Source::Venv));
        assert_eq!(pick(true, true, true, true), Some(Source::Packaged));
        assert_eq!(pick(true, true, false, true), Some(Source::Venv)); // asked for a bundle that is not there
        assert_eq!(pick(true, false, true, false), Some(Source::Packaged));
        assert_eq!(pick(true, false, false, false), None);
    }

    #[test]
    fn release_only_runs_the_bundle() {
        assert_eq!(pick(false, false, true, false), Some(Source::Packaged));
        assert_eq!(pick(false, false, false, false), None);
    }

    #[test]
    fn tokens_are_long_and_unique() {
        let (a, b) = (token(), token());
        assert_eq!(a.len(), 64);
        assert_ne!(a, b);
    }

    #[test]
    fn event_frames_parse() {
        let m = serde_json::from_str(r#"{"type":"event","kind":"transcript","payload":{"channel":"me","line_id":1,"text":"hi","final":true,"t_ms":5}}"#);
        assert!(matches!(m, Ok(Incoming::Event { ref kind, .. }) if kind == "transcript"));
    }

    #[test]
    fn incoming_frames_parse() {
        assert!(matches!(serde_json::from_str(r#"{"type":"hello_ok","version":"1"}"#), Ok(Incoming::HelloOk)));
        assert!(matches!(
            serde_json::from_str(r#"{"type":"result","id":"a","kind":"ping","payload":{"n":1}}"#),
            Ok(Incoming::Result { .. })
        ));
        assert!(matches!(
            serde_json::from_str(r#"{"type":"error","id":"a","code":"internal","message":"x"}"#),
            Ok(Incoming::Error { .. })
        ));
        assert!(matches!(serde_json::from_str(r#"{"type":"cancelled","id":"a","kind":"k"}"#), Ok(Incoming::Cancelled { .. })));
    }
}
