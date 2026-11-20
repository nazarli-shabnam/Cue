"""Raw device frames -> float32 mono 16 kHz."""
import numpy as np

TARGET_SR = 16000


def to_16k_mono(data: bytes, channels: int, sample_rate: int) -> np.ndarray:
    a = np.frombuffer(data, dtype=np.int16).astype(np.float32) / 32768.0
    if channels > 1:
        a = a[: len(a) // channels * channels].reshape(-1, channels).mean(axis=1)
    if sample_rate == TARGET_SR or len(a) == 0:
        return a
    if sample_rate % TARGET_SR == 0:  # 48 kHz: average each group (cheap low-pass, then decimate)
        k = sample_rate // TARGET_SR
        return a[: len(a) // k * k].reshape(-1, k).mean(axis=1)
    n = int(len(a) * TARGET_SR / sample_rate)
    return np.interp(np.linspace(0, len(a) - 1, n), np.arange(len(a)), a).astype(np.float32)
