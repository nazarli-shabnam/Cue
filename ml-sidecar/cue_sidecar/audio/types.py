from collections.abc import Callable
from threading import Event
from typing import Protocol

import numpy as np


class Source(Protocol):
    """An audio source. `done` is set when it will deliver no more audio (files); devices never set it."""

    name: str
    done: Event

    def start(self, put: Callable[[np.ndarray], None]) -> None: ...
    def stop(self) -> None: ...
