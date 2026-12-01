"""wayside, checkpointing for agent sessions with a Rust core.

This package is the thin Python face of the wayside library.
Each function calls the library and returns plain dictionaries of
the facts the command line reports, and a refusal raises a
subclass of WaysideError carrying the same message text the
command line prints. RefusalError covers the plain refusals,
InvalidNameError a session id or sequence in the wrong shape,
NotFoundError a session or checkpoint missing from the store,
CorruptError a manifest or payload that cannot be read as it was
recorded, and TargetError a restore target the store may not
write, mirroring the library's five error variants one for one.

The TypedDict shapes below name the dictionaries the functions
return, so a caller under a strict typecheck reads named shapes
rather than bare dictionaries. The shapes mirror the stub file
standing beside this module, and the stub declares the same
operations against them.
"""

from __future__ import annotations

import os
from typing import Dict, List, Optional, TypedDict, Union

from ._wayside import (
    CorruptError,
    InvalidNameError,
    NotFoundError,
    RefusalError,
    TargetError,
    WaysideError,
    checkpoint,
    compare,
    fork,
    list,
    restore,
    rewind,
    show,
    verify,
)

StrPath = Union[str, os.PathLike[str]]


class MemoryDict(TypedDict):
    sha256: str
    size: int


class _PayloadEntryRequired(TypedDict):
    path: str
    sha256: str
    size: int


class FileEntryDict(_PayloadEntryRequired, total=False):
    executable: bool


class DatabaseMemberDict(_PayloadEntryRequired, total=False):
    executable: bool


class DatabaseDict(TypedDict):
    bundle_sha256: str
    members: List[DatabaseMemberDict]
    path: str


class ForkedFromDict(TypedDict):
    sequence: int
    session: str


class _ManifestRequired(TypedDict):
    created_at: str
    databases: List[DatabaseDict]
    directories: List[str]
    env: Dict[str, str]
    files: List[FileEntryDict]
    forked_from: Optional[ForkedFromDict]
    format: str
    memory: MemoryDict
    sequence: int
    session: str


class ManifestDict(_ManifestRequired, total=False):
    lease_epoch: int
    note: str


class CheckpointInfoDict(TypedDict):
    sequence: int
    created_at: str


class DatabaseStandingDict(TypedDict):
    path: str
    standing: str


class ComparisonDict(TypedDict):
    session: str
    first: int
    second: int
    databases: List[DatabaseStandingDict]


__all__ = [
    "CorruptError",
    "InvalidNameError",
    "NotFoundError",
    "RefusalError",
    "TargetError",
    "WaysideError",
    "CheckpointInfoDict",
    "ComparisonDict",
    "DatabaseDict",
    "DatabaseMemberDict",
    "DatabaseStandingDict",
    "FileEntryDict",
    "ForkedFromDict",
    "ManifestDict",
    "MemoryDict",
    "StrPath",
    "__version__",
    "checkpoint",
    "compare",
    "fork",
    "list",
    "restore",
    "rewind",
    "show",
    "verify",
]

__version__ = "1.0.0"
