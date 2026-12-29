"""Downloads one file over several connections, fast and with little memory."""

from __future__ import annotations

import asyncio
import os
from pathlib import Path
from typing import Callable, Mapping, NamedTuple, Optional, Union

from . import _downspout
from ._downspout import ChecksumError, DownloadError, Stopped, __version__

__all__ = ["ChecksumError", "Download", "DownloadError", "Progress", "Stopped", "download", "download_async", "start"]

_Path = Union[str, "os.PathLike[str]"]

# How often the progress is told, and how long Ctrl+C takes at most.
_STEP = 0.1


class Progress(NamedTuple):
    received: int
    """Bytes that are here, with those of an earlier try."""
    size: Optional[int]
    """None when the server does not say it."""
    speed: int
    """Bytes in a second, over the last three."""
    connections: int


class Download:
    """A download that was started. It stops when nobody has it any more."""

    def __init__(self, running: "_downspout.Running") -> None:
        self._running = running

    def progress(self) -> Progress:
        return Progress(*self._running.progress())

    def stop(self) -> None:
        """Returns at once. What is here already stays, so that the same download can go on later."""
        self._running.stop()

    def wait(self, timeout: Optional[float] = None) -> Path:
        """Where the file is, once it is whole. Raises TimeoutError when it still runs after so many seconds."""
        return self._wait(timeout, None)

    def _wait(self, timeout: Optional[float], tell: Optional[Callable[[Progress], object]]) -> Path:
        left = float("inf") if timeout is None else timeout
        while True:
            # In small steps, because Python hears Ctrl+C only in between.
            file = self._running.wait(max(min(left, _STEP), 0))
            if tell is not None:
                tell(self.progress())
            if file is not None:
                return Path(file)
            left -= _STEP
            if left <= 0:
                raise TimeoutError("The download still runs")


def start(
    url: str,
    file: Optional[_Path] = None,
    *,
    folder: Optional[_Path] = None,
    connections: Optional[int] = None,
    headers: Optional[Mapping[str, str]] = None,
    sha256: Optional[str] = None,
    limit: int = 0,
) -> Download:
    """Starts a download and returns at once.

    file: exactly this file. One that is there already is replaced once the new one is whole.
    folder: with the name that the server gives. A name that is taken gets a number. Without file and folder it is the
        current folder.
    connections: from 1 to 32. Without it, as many as make it faster.
    headers: more lines for the server, such as Authorization.
    sha256: the file has to have it, or there is a ChecksumError and no file.
    limit: the most bytes in a second. 0 is no limit.
    """
    if file is not None and folder is not None:
        raise ValueError("Give either file or folder")
    return Download(
        _downspout.start(
            url,
            None if file is None else os.fspath(file),
            None if folder is None else os.fspath(folder),
            connections,
            list((headers or {}).items()),
            sha256,
            limit,
        )
    )


def download(
    url: str,
    file: Optional[_Path] = None,
    *,
    folder: Optional[_Path] = None,
    connections: Optional[int] = None,
    headers: Optional[Mapping[str, str]] = None,
    sha256: Optional[str] = None,
    limit: int = 0,
    progress: Optional[Callable[[Progress], object]] = None,
) -> Path:
    """Downloads a file and returns where it is. See start for the choices.

    progress: is called about ten times a second, and once at the end.
    """
    running = start(
        url, file, folder=folder, connections=connections, headers=headers, sha256=sha256, limit=limit
    )
    try:
        return running._wait(None, progress)
    except BaseException:
        # Also for Ctrl+C, and when progress raises something.
        running.stop()
        raise


async def download_async(
    url: str,
    file: Optional[_Path] = None,
    *,
    folder: Optional[_Path] = None,
    connections: Optional[int] = None,
    headers: Optional[Mapping[str, str]] = None,
    sha256: Optional[str] = None,
    limit: int = 0,
    progress: Optional[Callable[[Progress], object]] = None,
) -> Path:
    """The same as download, for asyncio. When the task is cancelled, the download stops."""
    running = start(
        url, file, folder=folder, connections=connections, headers=headers, sha256=sha256, limit=limit
    )
    pause = 0.005
    try:
        while True:
            file_there = running._running.wait(0)
            if progress is not None and (file_there is not None or pause >= _STEP):
                progress(running.progress())
            if file_there is not None:
                return Path(file_there)
            await asyncio.sleep(pause)
            # A small file is there soon, and a large one needs nobody who asks all the time.
            pause = min(pause * 1.5, _STEP)
    except BaseException:
        running.stop()
        raise
