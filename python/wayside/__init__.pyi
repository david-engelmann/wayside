import os
import sys
from typing import Dict, List, Optional, TypedDict

if sys.version_info >= (3, 10):
    from typing import TypeAlias
else:
    from typing_extensions import TypeAlias

StrPath: TypeAlias = str | os.PathLike[str]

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
    env: dict[str, str]
    files: List[FileEntryDict]
    forked_from: ForkedFromDict | None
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

class WaysideError(Exception): ...
class RefusalError(WaysideError): ...
class InvalidNameError(WaysideError): ...
class NotFoundError(WaysideError): ...
class CorruptError(WaysideError): ...
class TargetError(WaysideError): ...

def checkpoint(
    store: StrPath,
    session: str,
    state: StrPath,
    env: dict[str, str] | None = None,
    memory: bytes | None = None,
    databases: List[str] | None = None,
) -> ManifestDict: ...
def restore(
    store: StrPath, session: str, sequence: int, target: StrPath
) -> ManifestDict: ...
def rewind(
    store: StrPath, session: str, sequence: int, target: StrPath
) -> ManifestDict: ...
def fork(
    store: StrPath, session: str, sequence: int, new_session: str
) -> ManifestDict: ...
def list(store: StrPath, session: str) -> List[CheckpointInfoDict]: ...
def show(store: StrPath, session: str, sequence: int) -> ManifestDict: ...
def verify(store: StrPath, session: str, sequence: int) -> ManifestDict: ...
def compare(
    store: StrPath, session: str, first: int, second: int
) -> ComparisonDict: ...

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

__version__: str
