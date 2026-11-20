"""Prompt construction. The transcript is context only; nothing else about the user's machine is sent."""

SYSTEM = (
    "You are a discreet copilot shown on the user's screen during a live conversation (meeting, interview or lesson). "
    "Answer the question the user gives you so they can read it at a glance and speak from it. "
    "Format: 2 to 5 short bullets starting with '- ' (one idea each, under 20 words). "
    "Only if code is essential, add ONE fenced code block after the bullets, kept short. "
    "No greeting, no preamble, no closing remarks, no headings."
)

MAX_CONTEXT_CHARS = 6000
MAX_LINES = 12


def build_messages(question: str, transcript: list[dict]) -> list[dict]:
    """`transcript` is [{"who": "me"|"remote", "text": str}], oldest first. Newest lines win when trimming."""
    lines = []
    budget = MAX_CONTEXT_CHARS
    for item in reversed(transcript[-MAX_LINES:]):
        who = "Me" if item.get("who") == "me" else "Remote"
        line = f"{who}: {str(item.get('text', '')).strip()}"
        if len(line) > budget:
            break
        budget -= len(line)
        lines.append(line)
    context = "\n".join(reversed(lines))
    user = f"Recent conversation:\n{context}\n\nQuestion: {question.strip()}" if context else f"Question: {question.strip()}"
    return [{"role": "system", "content": SYSTEM}, {"role": "user", "content": user}]
