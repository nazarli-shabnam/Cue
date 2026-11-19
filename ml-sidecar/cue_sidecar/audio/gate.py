"""Echo gate: when speakers are loud enough, the mic re-hears the remote side. Drop a mic line that is just that bleed."""
import re
from difflib import SequenceMatcher

WINDOW_S = 8.0
SIMILAR = 0.6
MIN_CHARS = 6  # too little text to judge, so keep it


def _norm(text: str) -> str:
    return re.sub(r"[^a-z0-9 ]+", "", text.lower()).strip()


class EchoGate:
    def __init__(self) -> None:
        self._remote: list[tuple[float, str]] = []

    def note_remote(self, text: str, t: float) -> None:
        n = _norm(text)
        if n:
            self._remote.append((t, n))
        self._remote = [(ts, x) for ts, x in self._remote if t - ts <= WINDOW_S]

    def is_echo(self, mic_text: str, t: float) -> bool:
        """True when `mic_text` matches recent remote speech. Never true while the remote side was silent."""
        m = _norm(mic_text)
        if len(m) < MIN_CHARS:
            return False
        for ts, r in self._remote:
            if t - ts > WINDOW_S:
                continue
            if m in r or r in m or SequenceMatcher(None, m, r).ratio() >= SIMILAR:
                return True
        return False
