"""Where model weights live: CUE_MODELS_DIR, else <repo>/models (gitignored)."""
import os
from pathlib import Path

MODELS = Path(os.environ.get("CUE_MODELS_DIR") or Path(__file__).resolve().parents[1] / "models")
