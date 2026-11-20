"""Turn the model's markdown (possibly half-streamed) into bullets and at most one code block."""
import re
from dataclasses import dataclass, field

_BULLET = re.compile(r"^\s*(?:[-*•]|\d+[.)])\s+(.*\S)\s*$")
_FENCE = re.compile(r"^\s*```\s*([\w+#.-]*)\s*$")


@dataclass
class Answer:
    bullets: list[str] = field(default_factory=list)
    code: dict | None = None  # {"lang": str, "text": str}


def parse(text: str) -> Answer:
    """Never raises. An unterminated code fence (still streaming) is shown as code so far."""
    out = Answer()
    in_code = False
    code_lang, code_lines = "", []
    for raw in text.split("\n"):
        fence = _FENCE.match(raw)
        if fence and not in_code:
            in_code, code_lang, code_lines = True, fence.group(1) or "text", []
            continue
        if fence and in_code:
            in_code = False
            if out.code is None:
                out.code = {"lang": code_lang, "text": "\n".join(code_lines)}
            continue
        if in_code:
            code_lines.append(raw)
            continue
        b = _BULLET.match(raw)
        if b:
            out.bullets.append(_clean(b.group(1)))
        elif raw.strip():
            if raw.startswith((" ", "\t")) and out.bullets:
                out.bullets[-1] += " " + _clean(raw)  # wrapped continuation of the previous bullet
            else:
                out.bullets.append(_clean(raw))  # prose line: show it rather than lose it
    if in_code and out.code is None and any(line.strip() for line in code_lines):
        out.code = {"lang": code_lang, "text": "\n".join(code_lines)}
    return out


def _clean(s: str) -> str:
    return re.sub(r"\*\*(.+?)\*\*", r"\1", s.strip())  # the HUD does not render markdown emphasis
