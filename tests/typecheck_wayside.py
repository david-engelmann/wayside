"""Strict typecheck harness for the wayside Python surface.

This module is never executed by the test suite for its behaviour. It
stands so the strict typecheck in the binding CI job judges every
operation of the stub against named TypedDict shapes, and the binding
smoke test imports it to prove the module typechecks and loads.
"""

from pathlib import Path

import wayside
from wayside import (
    CheckpointInfoDict,
    ComparisonDict,
    ManifestDict,
)


def exercise_all_signatures(store: Path, state: Path, target: Path) -> None:
    manifest: ManifestDict = wayside.checkpoint(
        store,
        "session-a",
        state,
        env={"MODE": "test"},
        memory=b"remembered",
        databases=["db/app.db"],
    )
    sequence: int = manifest["sequence"]
    created_at: str = manifest["created_at"]
    file_count: int = len(manifest["files"])
    memory_size: int = manifest["memory"]["size"]
    assert sequence >= 1
    assert created_at
    assert file_count >= 0
    assert memory_size >= 0

    restored: ManifestDict = wayside.restore(store, "session-a", sequence, target)
    assert restored["session"] == "session-a"

    rewound: ManifestDict = wayside.rewind(store, "session-a", sequence, target)
    assert rewound["sequence"] == sequence

    forked: ManifestDict = wayside.fork(store, "session-a", sequence, "session-b")
    forked_from = forked["forked_from"]
    assert forked_from is not None
    assert forked_from["session"] == "session-a"

    infos: list[CheckpointInfoDict] = wayside.list(store, "session-a")
    first_sequence: int = infos[0]["sequence"]
    assert first_sequence == sequence

    shown: ManifestDict = wayside.show(store, "session-a", sequence)
    assert shown["format"].startswith("wayside-checkpoint/")

    verified: ManifestDict = wayside.verify(store, "session-a", sequence)
    assert verified["session"] == "session-a"

    comparison: ComparisonDict = wayside.compare(store, "session-a", 1, sequence)
    first: int = comparison["first"]
    second: int = comparison["second"]
    assert first <= second
    for standing in comparison["databases"]:
        path: str = standing["path"]
        state_name: str = standing["standing"]
        assert path
        assert state_name

    try:
        wayside.show(store, "session-a", 9999)
    except wayside.NotFoundError as error:
        message: str = str(error)
        assert message

    caught: tuple[type[wayside.WaysideError], ...] = (
        wayside.RefusalError,
        wayside.InvalidNameError,
        wayside.NotFoundError,
        wayside.CorruptError,
        wayside.TargetError,
    )
    assert len(caught) == 5

    version: str = wayside.__version__
    assert version.count(".") == 2
