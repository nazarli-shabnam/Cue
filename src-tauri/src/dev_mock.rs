//! Debug-build-only canned content so the HUD can be exercised before the transcript (M4) and LLM (M5) exist.
use crate::hud::{Code, Content};

pub const TRANSCRIPT: &str = "…so how would you scale the write path?";

pub fn sample() -> Content {
    Content {
        question: Some("How would you scale the write path?".into()),
        bullets: vec![
            "Shard by tenant id; keep hot partitions small".into(),
            "Queue writes, batch to the DB, use idempotent keys".into(),
            "Cache reads and invalidate on write events".into(),
        ],
        code: Some(Code {
            lang: "python".into(),
            text: "def shard(key: str, n: int) -> int:\n    # stable hash so a key always maps to the same shard\n    return int(hashlib.md5(key.encode()).hexdigest(), 16) % n\n\n\ndef write(key, value):\n    shard_id = shard(key, N_SHARDS)\n    queue[shard_id].put((key, value))  # batched by a worker\n\n\ndef flush(shard_id):\n    batch = queue[shard_id].drain(max_items=500)\n    db[shard_id].bulk_upsert(batch)\n".into(),
        }),
    }
}

pub fn answer_for(question: &str) -> Content {
    Content {
        question: Some(question.to_string()),
        bullets: vec![
            "(mock answer) State the idea in one sentence first".into(),
            "Give one concrete example from your experience".into(),
            "Mention the main trade-off, then stop".into(),
        ],
        code: None,
    }
}
