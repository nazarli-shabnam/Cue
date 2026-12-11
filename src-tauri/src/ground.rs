//! Ask the sidecar to find a named control in a window screenshot (OCR, then icon detector + ranker). 2-4 s per call, so callers
//! run it off their hot path. The sidecar answers with a normalized box; this module maps it to physical desktop pixels.
use crate::sidecar::{Handle, Reply};
use crate::tutor::Rect;
use crate::win32::capture;
use base64::Engine;
use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub rect: Rect,
    pub stage: String,
    pub ms: u64,
}

/// Normalized [x0,y0,x1,y1] of the shot -> physical rect, clamped to the shot. None when it has no area.
pub fn to_physical(b: [f64; 4], origin: Rect) -> Option<Rect> {
    let at = |v: f64, start: i32, len: i32| start + (v.clamp(0.0, 1.0) * len as f64).round() as i32;
    let (x0, y0) = (at(b[0], origin.x, origin.w), at(b[1], origin.y, origin.h));
    let (x1, y1) = (at(b[2], origin.x, origin.w), at(b[3], origin.y, origin.h));
    (x1 > x0 && y1 > y0).then(|| Rect::new(x0, y0, x1 - x0, y1 - y0))
}

/// Sidecar `ground` result -> Hit. Ok(None) = nothing matched; Err = the sidecar could not run (models missing, bad image).
pub fn parse(v: &Value, origin: Rect) -> Result<Option<Hit>, String> {
    let stage = v["stage"].as_str().unwrap_or("none");
    if stage == "error" {
        return Err(v["message"].as_str().unwrap_or("grounding failed").to_string());
    }
    let Some(b) = v["box"].as_array().filter(|a| a.len() == 4) else { return Ok(None) };
    let Ok(b) = <[f64; 4]>::try_from(b.iter().filter_map(Value::as_f64).collect::<Vec<_>>()) else { return Ok(None) };
    Ok(to_physical(b, origin).map(|rect| Hit { rect, stage: stage.to_string(), ms: v["ms"].as_u64().unwrap_or(0) }))
}

/// Capture window `raw` and ground `instruction` in it.
pub async fn locate(sidecar: &Handle, raw: isize, instruction: &str) -> Result<Option<Hit>, String> {
    let shot = tauri::async_runtime::spawn_blocking(move || capture::window(raw))
        .await
        .map_err(|e| e.to_string())?
        .ok_or("could not capture the window")?;
    let image_b64 = base64::engine::general_purpose::STANDARD.encode(&shot.bmp);
    match sidecar.request("ground", json!({"image_b64": image_b64, "instruction": instruction})).await {
        Reply::Result(v) => parse(&v, shot.origin),
        Reply::Error(e) => Err(format!("The assistant is not available: {e}")),
        Reply::Cancelled => Err("superseded".into()),
    }
}

/// Locate a named control in window `raw`: UI Automation first (exact and fast), then the grounding sidecar.
pub async fn find(sidecar: &Handle, raw: isize, query: &str) -> Result<Option<Hit>, String> {
    let instruction = format!("Click the {query}");
    let q = instruction.clone();
    let t = std::time::Instant::now();
    #[cfg(debug_assertions)]
    let skip_uia = std::env::var_os("CUE_GROUND_SKIP_UIA").is_some(); // live checks: force the sidecar path
    #[cfg(not(debug_assertions))]
    let skip_uia = false;
    let uia = tauri::async_runtime::spawn_blocking(move || {
        if skip_uia {
            return None;
        }
        crate::win32::uia::elements(raw).ok().and_then(|e| crate::uia_match::rank(&q, &e).first().map(|(e, _)| e.rect))
    })
    .await
    .ok()
    .flatten();
    if let Some(rect) = uia {
        return Ok(Some(Hit { rect, stage: "uia".into(), ms: t.elapsed().as_millis() as u64 }));
    }
    // Live checks: the visual fallback guesses a box even for a control that does not exist, so a miss has to be forced.
    #[cfg(debug_assertions)]
    if std::env::var("CUE_GROUND_MISS").is_ok_and(|m| !m.is_empty() && query.contains(&m)) {
        return Ok(None);
    }
    locate(sidecar, raw, &instruction).await
}

#[cfg(test)]
mod tests {
    use super::*;

    const O: Rect = Rect { x: 100, y: 50, w: 1000, h: 500 };

    #[test]
    fn maps_a_normalized_box_to_desktop_pixels() {
        assert_eq!(to_physical([0.1, 0.2, 0.3, 0.4], O), Some(Rect::new(200, 150, 200, 100)));
    }

    #[test]
    fn clamps_to_the_shot_and_rejects_empty_boxes() {
        assert_eq!(to_physical([-0.5, 0.9, 0.2, 1.5], O), Some(Rect::new(100, 500, 200, 50)));
        assert_eq!(to_physical([0.5, 0.5, 0.5, 0.9], O), None);
        assert_eq!(to_physical([1.2, 0.0, 1.5, 1.0], O), None);
    }

    #[test]
    fn parses_hits_misses_and_errors() {
        let hit = parse(&json!({"box": [0.1, 0.2, 0.3, 0.4], "stage": "ranker", "ms": 2100}), O).unwrap().unwrap();
        assert_eq!((hit.rect, hit.stage.as_str(), hit.ms), (Rect::new(200, 150, 200, 100), "ranker", 2100));
        assert_eq!(parse(&json!({"box": null, "stage": "none", "ms": 5}), O), Ok(None));
        assert_eq!(
            parse(&json!({"box": null, "stage": "error", "message": "models are missing"}), O),
            Err("models are missing".to_string())
        );
    }
}
