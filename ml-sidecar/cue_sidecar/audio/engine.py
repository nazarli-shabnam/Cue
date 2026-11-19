"""Speech engines. `open_stream` returns an object with add_audio(float32 16 kHz) / close(); line updates arrive on
`on_line(line_id, text, final)` from whichever thread feeds the audio."""
from collections.abc import Callable
from typing import Protocol

import numpy as np

OnLine = Callable[[int, str, bool], None]


class Stream(Protocol):
    def add_audio(self, samples: np.ndarray) -> None: ...
    def close(self) -> None: ...


class Engine(Protocol):
    def open_stream(self, on_line: OnLine) -> Stream: ...
    def close(self) -> None: ...


class MoonshineEngine:
    """Moonshine streaming model (VAD and segmentation built in). Tiny by default: the medium model used ~97% of a
    core on continuous speech, tiny ~29%."""

    def __init__(self, arch: str = "TINY_STREAMING", update_interval: float = 1.0):
        import moonshine_voice as mv  # lazy: heavy import and model download only when listening starts

        path, model_arch = mv.get_model_for_language("en", mv.ModelArch[arch])
        self._mv = mv
        self._tr = mv.Transcriber(path, model_arch, update_interval=update_interval)

    def open_stream(self, on_line: OnLine) -> Stream:
        from moonshine_voice.transcriber import LineCompleted

        stream = self._tr.create_stream()
        last: dict[int, str] = {}

        def listener(ev) -> None:
            line = ev.line
            final = isinstance(ev, LineCompleted)
            if not final and last.get(line.line_id) == line.text:
                return  # LineUpdated fires often without a text change
            last[line.line_id] = line.text
            if final:
                last.pop(line.line_id, None)
            if line.text.strip():
                on_line(line.line_id, line.text, final)

        stream.add_listener(listener)
        stream.start()
        return _MoonshineStream(stream)

    def close(self) -> None:
        self._tr.close()


class _MoonshineStream:
    def __init__(self, stream) -> None:
        self._s = stream

    def add_audio(self, samples: np.ndarray) -> None:
        self._s.add_audio(samples.tolist(), 16000)

    def close(self) -> None:
        try:
            self._s.stop()  # flushes the last line
        finally:
            self._s.close()
