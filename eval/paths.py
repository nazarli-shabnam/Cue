"""Where model weights live: CUE_MODELS_DIR, else `models/` next to the packaged sidecar, else <repo>/models (gitignored)."""
import os
import sys
from pathlib import Path


def _default() -> Path:
    if getattr(sys, "frozen", False):  # PyInstaller build: build.ps1 stages the weights beside the exe
        return Path(sys.executable).resolve().parent / "models"
    return Path(__file__).resolve().parents[1] / "models"


MODELS = Path(os.environ.get("CUE_MODELS_DIR") or _default())


class ModelLoadError(Exception):
    """A model file exists but cannot be opened (corrupt, wrong version, unreadable). Carries a short message without paths."""
