"""Audio sources. Each delivers float32 mono 16 kHz chunks to `put`. Nothing here writes audio to disk."""
import threading
import time
import wave
from collections.abc import Callable

import numpy as np

from .resample import to_16k_mono

Put = Callable[[np.ndarray], None]

STALL_S = 5.0  # a microphone delivers audio (silence included) all the time: this long with none means the device is gone


class AudioError(Exception):
    """A device is missing or cannot be opened; the message is shown to the user."""


LOOPBACK_SUFFIX = " [Loopback]"  # how pyaudiowpatch names the loopback twin of an output device


def pick_loopback(out_name: str, loopbacks: list[dict]) -> dict:
    """The loopback twin of the output device `out_name`: the exact twin if there is one, else the only device whose name
    contains it. Several partial matches are an error that names them, never a guess."""
    for d in loopbacks:
        if d["name"] == out_name + LOOPBACK_SUFFIX:
            return d
    partial = [d for d in loopbacks if out_name in d["name"]]
    if len(partial) == 1:
        return partial[0]
    if partial:
        raise AudioError("More than one loopback device matches the default speakers: " + "; ".join(d["name"] for d in partial))
    raise AudioError("No loopback device for the default speakers")


class DeviceSource:
    """WASAPI mic or loopback (what the speakers play) through pyaudiowpatch. Loopback delivers nothing while the
    system is silent, which is normal and simply means no speech."""

    def __init__(self, kind: str):
        assert kind in ("mic", "loopback")
        self.kind = kind
        self.name = ""
        self.done = threading.Event()  # never set: devices run until stopped
        self.heard = False  # any audio since the last start (a silent loopback is normal; a silent mic is not)
        self._last_audio = 0.0
        self._put: Put | None = None
        self._pa = None
        self._stream = None

    def _pick(self, p, pa) -> dict:
        """The device `start` would open now: the current default input, or the loopback of the default speakers."""
        api = p.get_host_api_info_by_type(pa.paWASAPI)
        if self.kind == "mic":
            return p.get_device_info_by_index(api["defaultInputDevice"])
        out = p.get_device_info_by_index(api["defaultOutputDevice"])
        return pick_loopback(out["name"], list(p.get_loopback_device_info_generator()))

    def start(self, put: Put) -> None:
        import pyaudiowpatch as pa

        self._put = put
        self.heard = False
        self._last_audio = time.monotonic()
        self._pa = p = pa.PyAudio()
        try:
            dev = self._pick(p, pa)
            channels, rate = int(dev["maxInputChannels"]), int(dev["defaultSampleRate"])
            if channels < 1:
                raise AudioError(f"{self.kind} device has no input channels")

            def cb(data, frames, t, status):
                self._last_audio = time.monotonic()
                self.heard = True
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

    def needs_restart(self) -> bool:
        """The device went away (a mic that stopped delivering) or Windows now defaults to a different one."""
        if self.kind == "mic" and time.monotonic() - self._last_audio > STALL_S:
            return True
        import pyaudiowpatch as pa

        p = None
        try:
            p = pa.PyAudio()
            return self._pick(p, pa)["name"] != self.name
        except Exception:
            return False  # no device to compare with: the stall check above covers a mic that vanished
        finally:
            if p is not None:
                p.terminate()

    def restart(self) -> None:
        """Close the device and open whatever is the default now."""
        assert self._put is not None
        self.stop()
        self.start(self._put)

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
