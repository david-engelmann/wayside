"""Smoke tests for the Python binding over the wayside library.

The suite drives the full lifecycle through the binding against a
real store the library builds on disk, checkpoints and payloads
and manifests included, and checks the facts each call returns
against the disk and against each other. The cargo suite remains
the gate for the library itself, and this file is the consumer
proof that a Python caller can drive the same lifecycle the
command line drives.
"""

import pytest

import wayside


def write_state(state, plan):
    state.mkdir(parents=True, exist_ok=True)
    (state / "plan.txt").write_text(plan)
    work = state / "work"
    work.mkdir(exist_ok=True)
    (work / "notes.txt").write_text("notes stay the same")


def files_by_path(manifest):
    return {entry["path"]: entry for entry in manifest["files"]}


def test_the_full_lifecycle_through_the_binding(tmp_path):
    store = str(tmp_path / "store")
    state = tmp_path / "state"

    write_state(state, "first plan")
    first = wayside.checkpoint(
        store, "alpha", str(state), env={"MODE": "one"}, memory=b"memory one"
    )
    assert first["format"] == "wayside-checkpoint/1"
    assert first["session"] == "alpha"
    assert first["sequence"] == 1
    assert first["env"] == {"MODE": "one"}
    assert first["memory"]["size"] == 10
    assert first["forked_from"] is None
    entries = files_by_path(first)
    assert entries["plan.txt"]["size"] == 10
    assert entries["work/notes.txt"]["size"] == 19

    write_state(state, "second plan")
    second = wayside.checkpoint(store, "alpha", str(state))
    assert second["sequence"] == 2
    assert second["env"] == {}
    assert second["memory"]["size"] == 0

    rows = wayside.list(store, "alpha")
    assert [row["sequence"] for row in rows] == [1, 2]
    assert rows[0]["created_at"] == first["created_at"]
    assert rows[1]["created_at"] == second["created_at"]

    shown = wayside.show(store, "alpha", 1)
    assert shown == first

    target = tmp_path / "restored"
    restored = wayside.restore(store, "alpha", 1, str(target))
    assert restored == first
    assert (target / "plan.txt").read_text() == "first plan"
    assert (target / "work" / "notes.txt").read_text() == "notes stay the same"
    assert "MODE=one" in (target / "wayside.env").read_text()
    assert (target / "wayside.memory").read_bytes() == b"memory one"

    forked = wayside.fork(store, "alpha", 1, "beta")
    assert forked["session"] == "beta"
    assert forked["sequence"] == 1
    assert forked["forked_from"] == {"session": "alpha", "sequence": 1}
    assert [row["sequence"] for row in wayside.list(store, "beta")] == [1]

    beta_target = tmp_path / "beta-restored"
    wayside.restore(store, "beta", 1, str(beta_target))
    assert (beta_target / "plan.txt").read_text() == "first plan"

    write_state(state, "third plan")
    third = wayside.checkpoint(store, "alpha", str(state))
    assert third["sequence"] == 3

    rewound_target = tmp_path / "rewound"
    rewound = wayside.rewind(store, "alpha", 2, str(rewound_target))
    assert rewound == second
    assert (rewound_target / "plan.txt").read_text() == "second plan"


def test_refusals_raise_with_the_command_line_messages(tmp_path):
    store = str(tmp_path / "store")
    state = tmp_path / "state"
    write_state(state, "first plan")
    wayside.checkpoint(store, "alpha", str(state))

    with pytest.raises(wayside.InvalidNameError) as invalid:
        wayside.checkpoint(store, "Not A Name", str(state))
    assert str(invalid.value) == (
        "invalid session id 'Not A Name', use one path safe component "
        "of lowercase letters and digits and hyphens and underscores, "
        "at most 64 characters long"
    )

    with pytest.raises(wayside.NotFoundError) as missing:
        wayside.show(store, "gamma", 1)
    assert str(missing.value) == (
        f"session gamma holds no checkpoint 1 in the store at {store}"
    )

    with pytest.raises(wayside.RefusalError) as newest:
        wayside.rewind(store, "alpha", 1, str(tmp_path / "target"))
    assert "is the newest checkpoint of session alpha" in str(newest.value)

    manifest = (
        tmp_path
        / "store"
        / "sessions"
        / "alpha"
        / "checkpoints"
        / "000001"
        / "manifest.json"
    )
    manifest.write_bytes(b"this is not a manifest")
    with pytest.raises(wayside.CorruptError) as corrupt:
        wayside.show(store, "alpha", 1)
    assert "is corrupt" in str(corrupt.value)

    with pytest.raises(wayside.WaysideError):
        wayside.show(store, "alpha", 1)


def test_restore_refuses_a_blocked_target_as_target_error(tmp_path):
    store = str(tmp_path / "store")
    state = tmp_path / "state"
    write_state(state, "first plan")
    wayside.checkpoint(store, "alpha", str(state))

    occupied = tmp_path / "occupied"
    occupied.mkdir()
    (occupied / "plan.txt").write_text("someone else's work")
    with pytest.raises(wayside.TargetError) as not_empty:
        wayside.restore(store, "alpha", 1, str(occupied))
    assert "is not empty" in str(not_empty.value)
    assert (occupied / "plan.txt").read_text() == "someone else's work"
    assert not (occupied / "work").exists()

    standing = tmp_path / "standing-file"
    standing.write_text("a file, not a directory")
    with pytest.raises(wayside.TargetError) as not_a_directory:
        wayside.restore(store, "alpha", 1, str(standing))
    assert "exists and is not a directory" in str(not_a_directory.value)
    assert standing.read_text() == "a file, not a directory"


def test_the_database_lifecycle_through_the_binding(tmp_path):
    import hashlib

    store = str(tmp_path / "store")
    state = tmp_path / "state"
    data = state / "data"
    data.mkdir(parents=True)
    main_bytes = b"binding database main bytes"
    wal_bytes = b"binding wal bytes"
    (data / "app.db").write_bytes(main_bytes)
    (data / "app.db-wal").write_bytes(wal_bytes)

    first = wayside.checkpoint(
        store, "alpha", str(state), databases=["data/app.db"]
    )
    assert first["format"] == "wayside-checkpoint/2"
    assert first["files"] == []
    (database,) = first["databases"]
    assert database["path"] == "data/app.db"
    assert database["bundle_sha256"] == hashlib.sha256(
        main_bytes + wal_bytes
    ).hexdigest()
    members = database["members"]
    assert [member["path"] for member in members] == [
        "data/app.db",
        "data/app.db-wal",
    ]
    assert members[0]["sha256"] == hashlib.sha256(main_bytes).hexdigest()
    assert members[0]["size"] == len(main_bytes)
    assert members[1]["sha256"] == hashlib.sha256(wal_bytes).hexdigest()

    verified = wayside.verify(store, "alpha", 1)
    assert verified == first

    second = wayside.checkpoint(store, "alpha", str(state), databases=["data/app.db"])
    compared = wayside.compare(store, "alpha", 1, 2)
    assert compared == {
        "session": "alpha",
        "first": 1,
        "second": 2,
        "databases": [{"path": "data/app.db", "standing": "equal"}],
    }

    (data / "app.db-wal").write_bytes(b"binding wal bytes, changed")
    wayside.checkpoint(store, "alpha", str(state), databases=["data/app.db"])
    changed = wayside.compare(store, "alpha", 2, 3)
    assert changed["databases"] == [
        {"path": "data/app.db", "standing": "different"}
    ]

    plain = wayside.checkpoint(store, "alpha", str(state))
    assert plain["format"] == "wayside-checkpoint/1"
    assert plain["databases"] == []
    one_side = wayside.compare(store, "alpha", 4, 3)
    assert one_side["databases"] == [
        {"path": "data/app.db", "standing": "only_second"}
    ]

    # WS-A61: the reverse comparison, the only_first word for
    # the same staging.
    other_side = wayside.compare(store, "alpha", 3, 4)
    assert other_side["databases"] == [
        {"path": "data/app.db", "standing": "only_first"}
    ]

    target = tmp_path / "restored"
    wayside.restore(store, "alpha", 1, str(target))
    assert (target / "data" / "app.db").read_bytes() == main_bytes
    assert (target / "data" / "app.db-wal").read_bytes() == wal_bytes

    forked = wayside.fork(store, "alpha", 1, "beta")
    assert forked["format"] == "wayside-checkpoint/2"
    assert forked["databases"] == first["databases"]

    with pytest.raises(wayside.RefusalError) as refused:
        wayside.checkpoint(
            store,
            "alpha",
            str(state),
            databases=["data/app.db", "data/app.db"],
        )
    assert str(refused.value) == "the database path data/app.db is declared twice"


def test_sequence_refuses_booleans(tmp_path):
    store = str(tmp_path / "store")
    state = tmp_path / "state"
    write_state(state, "first plan")
    wayside.checkpoint(store, "alpha", str(state))

    with pytest.raises(TypeError) as shown:
        wayside.show(store, "alpha", True)
    assert str(shown.value) == "sequence must be an integer, not a boolean"

    with pytest.raises(TypeError) as restored:
        wayside.restore(store, "alpha", False, str(tmp_path / "target"))
    assert str(restored.value) == "sequence must be an integer, not a boolean"

    assert not (tmp_path / "target").exists()
    assert wayside.show(store, "alpha", 1)["sequence"] == 1


def test_the_directories_lifecycle_through_the_binding(tmp_path):
    store = str(tmp_path / "store")
    state = tmp_path / "state"
    state.mkdir(parents=True)
    (state / "plan.txt").write_text("first plan")
    (state / "spool").mkdir()
    (state / "cache" / "deep").mkdir(parents=True)

    first = wayside.checkpoint(store, "alpha", str(state))
    assert first["format"] == "wayside-checkpoint/2"
    assert first["directories"] == ["cache", "cache/deep", "spool"]
    assert first["databases"] == []

    shown = wayside.show(store, "alpha", 1)
    assert shown == first

    target = tmp_path / "restored"
    restored = wayside.restore(store, "alpha", 1, str(target))
    assert restored == first
    assert (target / "spool").is_dir()
    assert (target / "cache" / "deep").is_dir()
    assert (target / "plan.txt").read_text() == "first plan"

    forked = wayside.fork(store, "alpha", 1, "beta")
    assert forked["directories"] == ["cache", "cache/deep", "spool"]

    plain_state = tmp_path / "plain-state"
    plain_state.mkdir()
    (plain_state / "plan.txt").write_text("plain plan")
    plain = wayside.checkpoint(store, "alpha", str(plain_state))
    assert plain["format"] == "wayside-checkpoint/1"
    assert plain["directories"] == []

def test_sequence_outside_the_i64_range_is_an_invalid_name(tmp_path):
    store = str(tmp_path / "store")
    state = tmp_path / "state"
    write_state(state, "first plan")
    wayside.checkpoint(store, "alpha", str(state))

    too_wide = 2**70
    with pytest.raises(wayside.InvalidNameError) as shown:
        wayside.show(store, "alpha", too_wide)
    assert str(shown.value) == (
        f"invalid sequence {too_wide}, use a positive integer"
    )

    with pytest.raises(wayside.InvalidNameError) as negative:
        wayside.show(store, "alpha", -too_wide)
    assert str(negative.value) == (
        f"invalid sequence {-too_wide}, use a positive integer"
    )

    target = tmp_path / "target"
    with pytest.raises(wayside.InvalidNameError):
        wayside.restore(store, "alpha", too_wide, str(target))
    assert not target.exists()

    with pytest.raises(wayside.InvalidNameError):
        wayside.compare(store, "alpha", 1, too_wide)


def test_manifest_dictionaries_stand_in_the_formats_field_order(tmp_path):
    store = str(tmp_path / "store")
    state = tmp_path / "state"
    data = state / "data"
    data.mkdir(parents=True)
    (data / "app.db").write_bytes(b"binding database main bytes")
    (data / "app.db-wal").write_bytes(b"binding wal bytes")
    (state / "plan.txt").write_text("first plan")
    (state / "spool").mkdir()

    first = wayside.checkpoint(
        store, "alpha", str(state), databases=["data/app.db"]
    )
    assert first["format"] == "wayside-checkpoint/2"
    assert list(first.keys()) == [
        "created_at",
        "databases",
        "directories",
        "env",
        "files",
        "forked_from",
        "format",
        "memory",
        "sequence",
        "session",
    ]
    (database,) = first["databases"]
    assert list(database.keys()) == ["bundle_sha256", "members", "path"]

    # The three dictionaries the pin above leaves unasserted
    # stand built in the same field order by the same
    # translation, and a consumer meets their order the same
    # way, so the pin's name covers them too.
    (file_entry,) = first["files"]
    assert list(file_entry.keys()) == ["path", "sha256", "size"]
    assert list(first["memory"].keys()) == ["sha256", "size"]
    for member in database["members"]:
        assert list(member.keys()) == ["path", "sha256", "size"]


def test_the_forked_manifest_dictionary_stands_in_the_formats_field_order(
    tmp_path,
):
    import json

    # The byte identity below stands on the forked manifest because
    # it carries every field the dictionary carries. An unforked
    # manifest's dictionary carries forked_from as None where the
    # stored rendering omits the field, so its serialization carries
    # one line the stored text does not.

    store = str(tmp_path / "store")
    state = tmp_path / "state"
    data = state / "data"
    data.mkdir(parents=True)
    (data / "app.db").write_bytes(b"binding database main bytes")
    (state / "plan.txt").write_text("first plan")
    (state / "spool").mkdir()
    wayside.checkpoint(store, "alpha", str(state), databases=["data/app.db"])

    forked = wayside.fork(store, "alpha", 1, "beta")
    assert list(forked["forked_from"].keys()) == ["sequence", "session"]

    stored = (
        tmp_path
        / "store"
        / "sessions"
        / "beta"
        / "checkpoints"
        / "000001"
        / "manifest.json"
    ).read_text()
    assert json.dumps(forked, indent=2) + "\n" == stored


def test_the_v3_store_through_the_binding(tmp_path):
    import hashlib
    import json
    import os
    import stat

    # A wayside-checkpoint/3 store built by hand. The
    # manifest names blob addresses and the payloads stand
    # in the blob store at the fan-out paths the addresses
    # name, finished read-only, and the binding reads,
    # verifies, and restores the checkpoint through its
    # standing signatures.
    script_bytes = b"#!/bin/sh\necho wayside\n"
    plain_bytes = b"plain binding bytes"
    memory_bytes = b"memory three"

    def place_blob(store_root, payload):
        digest = hashlib.sha256(payload).hexdigest()
        blob = store_root / "blobs" / digest[:2] / digest[2:]
        blob.parent.mkdir(parents=True, exist_ok=True)
        blob.write_bytes(payload)
        os.chmod(blob, 0o444)
        return digest

    store = tmp_path / "store"
    script_sha = place_blob(store, script_bytes)
    plain_sha = place_blob(store, plain_bytes)
    memory_sha = place_blob(store, memory_bytes)
    manifest = {
        "created_at": "2026-11-30T00:00:00+00:00",
        "env": {},
        "files": [
            {"path": "plain.txt", "sha256": plain_sha, "size": len(plain_bytes)},
            {
                "executable": True,
                "path": "run.sh",
                "sha256": script_sha,
                "size": len(script_bytes),
            },
        ],
        "format": "wayside-checkpoint/3",
        "lease_epoch": 7,
        "memory": {"sha256": memory_sha, "size": len(memory_bytes)},
        "note": "built by hand for the binding",
        "sequence": 1,
        "session": "alpha",
    }
    checkpoint_dir = store / "sessions" / "alpha" / "checkpoints" / "000001"
    checkpoint_dir.mkdir(parents=True)
    (checkpoint_dir / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")

    store_text = str(store)
    shown = wayside.show(store_text, "alpha", 1)
    assert shown["format"] == "wayside-checkpoint/3"
    assert shown["note"] == "built by hand for the binding"
    assert shown["lease_epoch"] == 7
    assert list(shown.keys()) == [
        "created_at",
        "databases",
        "directories",
        "env",
        "files",
        "forked_from",
        "format",
        "lease_epoch",
        "memory",
        "note",
        "sequence",
        "session",
    ]
    entries = files_by_path(shown)
    assert entries["run.sh"]["executable"] is True
    assert list(entries["run.sh"].keys()) == ["executable", "path", "sha256", "size"]
    assert "executable" not in entries["plain.txt"]

    verified = wayside.verify(store_text, "alpha", 1)
    assert verified == shown

    target = tmp_path / "restored"
    wayside.restore(store_text, "alpha", 1, str(target))
    assert (target / "run.sh").read_bytes() == script_bytes
    assert (target / "plain.txt").read_bytes() == plain_bytes
    assert (target / "wayside.memory").read_bytes() == memory_bytes
    if os.name == "posix":
        assert stat.S_IMODE(os.stat(target / "run.sh").st_mode) == 0o755
        assert stat.S_IMODE(os.stat(target / "plain.txt").st_mode) == 0o644

    # The store stands initialized, so a checkpoint through
    # the standing signature writes /3 with no new surface.
    state = tmp_path / "state"
    write_state(state, "first plan")
    followup = wayside.checkpoint(store_text, "beta", str(state))
    assert followup["format"] == "wayside-checkpoint/3"
    assert "note" not in followup
    assert "lease_epoch" not in followup
    blob = (
        store
        / "blobs"
        / followup["files"][0]["sha256"][:2]
        / followup["files"][0]["sha256"][2:]
    )
    assert blob.is_file()


def test_typed_shapes_and_version_parity():
    # WS-45: the version seats stand at 1.0.0 in parity across
    # the installed package, the root pyproject, and the root
    # manifest, and the TypedDict shapes resolve their hints
    # and carry the required and optional keys the manifest
    # reader produces. The stub standing beside the installed
    # package declares the same operations, shapes, and
    # export list as the runtime module.
    import ast
    import pathlib
    import typing

    try:
        import tomllib
    except ModuleNotFoundError:
        # Python 3.9 and 3.10 carry no stdlib tomllib, so the
        # parse runs through tomli on those versions. Every
        # job that runs this suite installs pytest first, and
        # pytest carries tomli as its own dependency on
        # Python below 3.11.
        import tomli as tomllib

    root = pathlib.Path(__file__).resolve().parents[1]
    pyproject = tomllib.loads((root / "pyproject.toml").read_text(encoding="utf-8"))
    assert pyproject["project"]["version"] == wayside.__version__
    assert wayside.__version__ == "1.0.0"
    cargo_text = (root / "Cargo.toml").read_text(encoding="utf-8")
    package_section = cargo_text.split("[package]", 1)[1].split("[", 1)[0]
    cargo_version = next(
        line.split('"')[1]
        for line in package_section.splitlines()
        if line.strip().startswith("version = ")
    )
    assert cargo_version == wayside.__version__

    shapes = (
        "ManifestDict",
        "CheckpointInfoDict",
        "ComparisonDict",
        "DatabaseDict",
        "DatabaseMemberDict",
        "FileEntryDict",
        "MemoryDict",
        "ForkedFromDict",
        "DatabaseStandingDict",
    )
    for name in shapes:
        shape = getattr(wayside, name)
        hints = typing.get_type_hints(shape)
        assert hints, name
    manifest_required = set(wayside.ManifestDict.__required_keys__)
    assert manifest_required == {
        "created_at",
        "databases",
        "directories",
        "env",
        "files",
        "forked_from",
        "format",
        "memory",
        "sequence",
        "session",
    }
    assert set(wayside.ManifestDict.__optional_keys__) == {"lease_epoch", "note"}
    assert set(wayside.FileEntryDict.__required_keys__) == {"path", "sha256", "size"}
    assert set(wayside.FileEntryDict.__optional_keys__) == {"executable"}
    assert set(wayside.ComparisonDict.__required_keys__) == {
        "session",
        "first",
        "second",
        "databases",
    }

    package_dir = pathlib.Path(wayside.__file__).parent
    stub_path = package_dir / "__init__.pyi"
    assert stub_path.is_file(), "the stub stands beside the installed package"
    assert (package_dir / "py.typed").is_file()
    tree = ast.parse(stub_path.read_text(encoding="utf-8"))
    functions = {node.name for node in tree.body if isinstance(node, ast.FunctionDef)}
    assert functions == {
        "checkpoint",
        "restore",
        "rewind",
        "fork",
        "list",
        "show",
        "verify",
        "compare",
    }
    classes = {node.name for node in tree.body if isinstance(node, ast.ClassDef)}
    assert set(shapes) <= classes
    assert {
        "WaysideError",
        "RefusalError",
        "InvalidNameError",
        "NotFoundError",
        "CorruptError",
        "TargetError",
    } <= classes
    stub_all = None
    for node in tree.body:
        if isinstance(node, ast.Assign) and any(
            isinstance(target, ast.Name) and target.id == "__all__"
            for target in node.targets
        ):
            stub_all = [elt.value for elt in node.value.elts]
    assert stub_all == list(wayside.__all__)

    import typecheck_wayside

    assert hasattr(typecheck_wayside, "exercise_all_signatures")
