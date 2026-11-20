"""Audio sources. Each delivers float32 mono 16 kHz chunks to `put`. Nothing here writes audio to disk."""
import threading
import time
import wave
from collections.abc import Callable

import numpy as np

from .resample import to_16k_mono

Put = Callable[[np.ndarray], None]


class AudioError(Exception):
    """A device is missing or cannot be opened; the message is shown to the user."""


class DeviceSource:
    """WASAPI mic or loopback (what the speakers play) through pyaudiowpatch. Loopback delivers nothing while the
    system is silent, which is normal and simply means no speech."""

    def __init__(self, kind: str):
        assert kind in ("mic", "loopback")
        self.kind = kind
        self.name = ""
        self.done = threading.Event()  # never set: devices run until stopped
        self._pa = None
        self._stream = None

    def start(self, put: Put) -> None:
        import pyaudiowpatch as pa

        self._pa = p = pa.PyAudio()
        try:
            api = p.get_host_api_info_by_type(pa.paWASAPI)
            if self.kind == "mic":
                dev = p.get_device_info_by_index(api["defaultInputDevice"])
            else:
                out = p.get_device_info_by_index(api["defaultOutputDevice"])
                dev = next((d for d in p.get_loopback_device_info_generator() if out["name"] in d["name"]), None)
                if dev is None:
                    raise AudioError("No loopback device for the default speakers")
            channels, rate = int(dev["maxInputChannels"]), int(dev["defaultSampleRate"])
            if channels < 1:
                raise AudioError(f"{self.kind} device has no input channels")

            def cb(data, frames, t, status):
                put(to_16k_mono(data, channels, rate))
                return (None, pa.paContinue)

            self._stream = p.open(
                format=pa.paInt16,
                channels=channels,
                rate=rate,
                input=True,
                input_device_index=dev["index"],
                frames_per_buffer=rate // 50,
                stream_callback=cb,
            )
            self.name = dev["name"]
        except AudioError:
            self.stop()
            raise
        except Exception as e:
            self.stop()
            raise AudioError(f"Cannot open {self.kind}: {e}") from e

    def stop(self) -> None:
        if self._stream is not None:
            try:
                self._stream.stop_stream()
                self._stream.close()
            except Exception:
                pass
            self._stream = None
        if self._pa is not None:
            self._pa.terminate()
            self._pa = None


class WavSource:
    """Plays a 16-bit PCM wav file into the pipeline (tests and debug checks; paced like a live device when realtime)."""

    def __init__(self, path: str, realtime: bool = True):
        self.path, self.realtime = path, realtime
        self.name = path.replace("\\", "/").rsplit("/", 1)[-1]
        self.done = threading.Event()
        self._stop = threading.Event()
        self._thread: threading.Thread | None = None

    def start(self, put: Put) -> None:
        try:
            w = wave.open(self.path, "rb")
        except (OSError, wave.Error) as e:
            raise AudioError(f"Cannot read {self.name}: {e}") from e
        with w:
            if w.getsampwidth() != 2:
                raise AudioError("Only 16-bit PCM wav files are supported")
            ch, sr, raw = w.getnchannels(), w.getframerate(), w.readframes(w.getnframes())

        def run() -> None:
            step = ch * 2 * (sr // 50)  # 20 ms
            t0 = time.monotonic()
            for i, off in enumerate(range(0, len(raw), step)):
                if self._stop.is_set():
                    break
                put(to_16k_mono(raw[off : off + step], ch, sr))
                if self.realtime:
                    wait = t0 + (i + 1) * 0.02 - time.monotonic()
                    if wait > 0:
                        time.sleep(wait)
            self.done.set()

        self._thread = threading.Thread(target=run, name="wav-source", daemon=True)
        self._thread.start()

    def stop(self) -> None:
        self._stop.set()
        if self._thread:
            self._thread.join(timeout=2)
