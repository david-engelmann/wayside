# wayside

Checkpointing for agent sessions that snapshots the full working state of files, env, agent memory, and declared database bundles, so any run can resume, fork, or rewind.

Wayside is one local binary backed by a Rust library, with a thin Python binding over the same library. You name a store and the directory holding a session's working state. Wayside records a checkpoint of that state in the store and later restores, forks, or rewinds from the record, verifying every payload against its recorded hash before placing a byte.

[![CI](https://github.com/david-engelmann/wayside/actions/workflows/ci.yml/badge.svg)](https://github.com/david-engelmann/wayside/actions/workflows/ci.yml)

```
{
  "created_at": "2026-11-07T10:45:35.797685+00:00",
  "databases": [
    {
      "bundle_sha256": "cf6f7f678940ee5a4d73c1beb4ae5e0c4c8821844f1a2752197d8e78fbfb353a",
      "members": [
        {
          "path": "data/app.db",
          "sha256": "41c1424c65739e60682daa49e3de58c009dc24007b89230b97f18f94ee6dc232",
          "size": 24
        },
        {
          "path": "data/app.db-wal",
          "sha256": "bc293021a8da2e2b2d61ea087543dfb70c8d00cc7c0919b13d02e3b62673aa2b",
          "size": 14
        }
      ],
      "path": "data/app.db"
    }
  ],
  "env": {
    "MODE": "one"
  },
  "files": [
    {
      "path": "plan.txt",
      "sha256": "206169b704a6c4dbbddbf078201bf005fe6d4986e45a0e4069db9a726833d623",
      "size": 11
    },
    {
      "path": "work/notes.txt",
      "sha256": "0b73e6b17eced328c4389f0849b97b5869e958f144ed27146bc225f5e96218da",
      "size": 20
    }
  ],
  "format": "wayside-checkpoint/2",
  "memory": {
    "sha256": "800a6ffe176e497c690ebc628c5d5476a26e173adbf1206659e2e4c596aa3835",
    "size": 11
  },
  "sequence": 1,
  "session": "demo"
}
```

## Run it

From a fresh clone, the bundled first run builds the wayside binary, then records two checkpoints of a small synthetic state directory, verifies the second, compares the two, and rewinds to the first. It runs in a scratch directory that it removes when it ends, and it needs a Rust toolchain. The first build fetches the crate dependencies.

```
git clone https://github.com/david-engelmann/wayside.git
cd wayside
cargo build -q --bin wayside
PATH="$PWD/target/debug:$PATH" bash examples/first_run.sh
```

```
session demo checkpoint 1
session demo checkpoint 2
verified session demo checkpoint 2
file plan.txt different
env MODE different
memory equal
rewound session demo to checkpoint 1 at rewound
first plan
# Written by wayside. Env recorded by the checkpoint, restored as a file.
MODE=one
```

The output is the same on every run, on Linux and on macOS. The script is [examples/first_run.sh](examples/first_run.sh).

## Scope and boundaries

| wayside does | wayside does not |
| --- | --- |
| Record the files, empty directories, declared env pairs, and memory document of one session state directory as a numbered checkpoint | Snapshot a database reached through a connection, a file outside the state directory, or state that lives only inside a running process |
| Record each declared database bundle inside the state directory as opaque bytes, refusing a bundle whose second reading differs from its first | Open a database format, take a lock on the database files, or record a bundle's -shm companion |
| Restore, fork, and rewind a checkpoint, verifying every payload against its recorded hash before placing a byte | Compress, encrypt, or sync checkpoints across machines |
| Verify a checkpoint without writing, and compare two checkpoints from their recorded digests | Run a daemon or a watcher |
| Keep payloads once in a content-addressed blob store, and maintain the store with gc, prune, and a sessions listing | Build dump or load tooling for any database |
| Run from the command line and from a thin Python binding over the same library | Wire itself into the mayfly or switchyard runtimes |

## Related repos

Wayside depends on none of these. Mayfly makes the box, switchyard furnishes it, and wayside remembers where everything was.

- [mayflybox](https://github.com/david-engelmann/mayflybox) runs one command in a disposable sandbox directory and deletes the directory when the command ends.
- [switchyard](https://github.com/david-engelmann/switchyard) furnishes isolated worktrees for parallel agents, each with its own branch, port range, database name, and env file.

## Docs

- [docs/README.md](docs/README.md) indexes the documentation and maps where each topic lives.
- [docs/GUIDE.md](docs/GUIDE.md) is the operator guide covering checkpointing, resume, overwrite, ignore filtering, maintenance, exit codes, and the Python API.
- [docs/BENCHMARKS.md](docs/BENCHMARKS.md) records the Copy-on-Write deduplication, restore, verification, and garbage collection benchmark methodology and measured results.
- [examples/README.md](examples/README.md) indexes the runnable command line and Rust library examples, including [examples/first_run.sh](examples/first_run.sh) and [examples/benchmark_cow.rs](examples/benchmark_cow.rs).
- [CONTRACT.md](CONTRACT.md) states every obligation the code holds, from the setup record through WS-46.
- [CHANGELOG.md](CHANGELOG.md) carries the 1.0.0 release notes.
- [ROADMAP.md](ROADMAP.md) states the fleet boundary and the path to v1.0.0.
- [python/wayside/__init__.pyi](python/wayside/__init__.pyi) is the typed surface of the Python binding.
- [AGENTS.md](AGENTS.md) is the operating discipline for work on this repo.

## Install

Install the `wayside` binary from crates.io.

```
cargo install wayside
```

Or install a prebuilt binary release with cargo-binstall, which downloads the matching GitHub release archive instead of compiling.

```
cargo binstall wayside
```

The Python package installs from PyPI the same way.

```
pip install wayside
```

The container image runs the tool with a checkpoint store and a state directory mounted in.

```
docker run --rm -v "$PWD:/work" ghcr.io/david-engelmann/wayside --help
```

To build from source instead, clone the repo and install the binary onto your path.

```
git clone https://github.com/david-engelmann/wayside.git
cd wayside
cargo install --path . --bin wayside
```

The install puts the wayside binary in the Cargo bin directory. On a default install that directory is ~/.cargo/bin, and it must stand on your PATH for the wayside command to resolve. The command names the wayside binary alone, because the repo builds its codepoint_scan helper in its own unpublished workspace crate for its own gate and the install is for the tool itself.

## Quickstart

The quickstart records one checkpoint of a small state directory and restores it. Run the commands in an empty directory, with the wayside binary on your path from the install above.

```
mkdir -p state
printf 'first plan\n' > state/plan.txt
printf 'memory one\n' > memory.md
wayside --store store checkpoint --state state --memory memory.md --env MODE=one demo
wayside --store store restore --target restored demo 1
cat restored/plan.txt
```

```
session demo checkpoint 1
restored session demo checkpoint 1 to restored
first plan
```

The checkpoint is number 1 of the session named demo, and the restore materializes it into the directory named restored. The recorded env pairs land in a file named wayside.env in the target, and the memory document lands in wayside.memory.

## Usage

Every command names the store first, with --store. Run the examples below in a separate empty directory from the quickstart. The runs below share one store and one session named demo, and each output block is the output of the commands above it, captured as printed.

### Record a checkpoint with a database bundle

A database bundle is declared by the path of its main file inside the state directory. The bundle is that file together with the file named by appending -wal and the file named by appending -journal, when each stands. The file named by appending -shm to the declared path is never part of a bundle and is never recorded. Capture reads and hashes every member, copies the members, and then reads and hashes every member again, and a bundle whose second reading differs from its first refuses the checkpoint and consumes no sequence. The capture takes no lock on the database files and freezes nothing, and a change a writer makes and undoes between the two readings is not detected.

The state directory below carries a plan, a notes file, and a database with its -wal and -shm companions standing.

```
mkdir -p state/work state/data
printf 'first plan\n' > state/plan.txt
printf 'notes stay the same\n' > state/work/notes.txt
printf 'demo database main bytes' > state/data/app.db
printf 'demo wal bytes' > state/data/app.db-wal
printf 'demo shm bytes' > state/data/app.db-shm
printf 'memory one\n' > memory.md
wayside --store store checkpoint --state state --memory memory.md --env MODE=one --database data/app.db demo
```

```
session demo checkpoint 1
```

### Show the manifest

Show prints the manifest of one checkpoint exactly as recorded. A checkpoint that declares at least one database or records at least one empty directory is written in the wayside-checkpoint/2 format, and a checkpoint that declares a database carries the databases field and a checkpoint that records an empty directory carries the directories field, and a checkpoint that does neither is written as wayside-checkpoint/1 with neither field. The manifest below records the bundle digest and each member's hash and size, and the -shm companion standing in the state directory appears nowhere in it.

```
wayside --store store show demo 1
```

```
{
  "created_at": "2026-11-07T10:45:35.797685+00:00",
  "databases": [
    {
      "bundle_sha256": "cf6f7f678940ee5a4d73c1beb4ae5e0c4c8821844f1a2752197d8e78fbfb353a",
      "members": [
        {
          "path": "data/app.db",
          "sha256": "41c1424c65739e60682daa49e3de58c009dc24007b89230b97f18f94ee6dc232",
          "size": 24
        },
        {
          "path": "data/app.db-wal",
          "sha256": "bc293021a8da2e2b2d61ea087543dfb70c8d00cc7c0919b13d02e3b62673aa2b",
          "size": 14
        }
      ],
      "path": "data/app.db"
    }
  ],
  "env": {
    "MODE": "one"
  },
  "files": [
    {
      "path": "plan.txt",
      "sha256": "206169b704a6c4dbbddbf078201bf005fe6d4986e45a0e4069db9a726833d623",
      "size": 11
    },
    {
      "path": "work/notes.txt",
      "sha256": "0b73e6b17eced328c4389f0849b97b5869e958f144ed27146bc225f5e96218da",
      "size": 20
    }
  ],
  "format": "wayside-checkpoint/2",
  "memory": {
    "sha256": "800a6ffe176e497c690ebc628c5d5476a26e173adbf1206659e2e4c596aa3835",
    "size": 11
  },
  "sequence": 1,
  "session": "demo"
}
```

### Verify a checkpoint

Verify reads the manifest and re-reads and re-hashes every recorded payload, the files, the memory document, and every database member. It writes nothing and creates nothing, and a payload whose bytes no longer match the record fails the run with a corrupt checkpoint error naming that payload. Passing --strict additionally recomputes each recorded database bundle digest from its verified members in bundle order and fails the run with a corrupt checkpoint error when the recorded digest disagrees, while bare verify keeps the WS-23 reading.

```
wayside --store store verify demo 1
```

```
verified session demo checkpoint 1
```

### Checkpoint again and compare

Compare reports the standing of the databases of two checkpoints from their recorded digests alone, and it reads no payload bytes. Change the plan and the wal, record a second checkpoint, and compare the two.

```
printf 'second plan\n' > state/plan.txt
printf 'demo wal bytes, changed' > state/data/app.db-wal
wayside --store store checkpoint --state state --memory memory.md --env MODE=one --database data/app.db demo
wayside --store store compare demo 1 2
```

```
session demo checkpoint 2
data/app.db different
```

### List the checkpoints

List prints one line per checkpoint, its sequence and the instant it was recorded.

```
wayside --store store list demo
```

```
1 2026-11-07T10:45:35.797685+00:00
2 2026-11-07T10:45:35.829128+00:00
```

### Restore a checkpoint

Restore verifies every recorded hash and size before it places a single byte, and on any mismatch it places nothing and leaves the target as it was found. Restoring the first checkpoint brings back the first plan and the original wal bytes, and the recorded env pairs land in wayside.env beside the restored state files.

```
wayside --store store restore --target restored demo 1
cat restored/plan.txt restored/wayside.env
```

```
restored session demo checkpoint 1 to restored
first plan
# Written by wayside. Env recorded by the checkpoint, restored as a file.
MODE=one
```

### Fork a checkpoint

Fork starts a new session from a named checkpoint. The first checkpoint of the forked session carries the source payloads and a record of where it forked from, naming the source session and sequence.

```
wayside --store store fork demo 1 beta
wayside --store store list beta
```

```
forked session demo checkpoint 1 to session beta checkpoint 1
1 2026-11-07T10:45:36.026155+00:00
```

### Rewind to an earlier checkpoint

Rewind restores a checkpoint earlier than the newest one, and naming the newest checkpoint is refused. With two checkpoints standing, rewinding to the first materializes the first plan again under a new target.

```
wayside --store store rewind --target rewound demo 1
```

```
rewound session demo to checkpoint 1 at rewound
```

### Overwrite a working tree and resume from a restore

Restore and rewind write into a target that does not exist or stands empty, and a populated target refuses. Naming --overwrite writes into a populated target instead, in two phases. The whole restored tree is staged beside the target and every staged payload is verified against its record there, and only then are entries exchanged one by one, by a kernel-atomic swap where the platform offers one and by a backup rollback where it does not. A target entry the checkpoint does not record is removed once every exchange has succeeded, so the target ends holding exactly the restored tree. A path named with --preserve, repeatably, is never touched, and the standing copy at a preserved path wins over the recorded one, which is how a live .git directory or a furnished .env.switchyard file survives a restore into an active worktree.

The recorded env pairs and the memory document land in the restored tree as wayside.env and wayside.memory, and --env-out and --memory-out write them to named paths instead, leaving the tree without either file. A restored tree can be checkpointed again as it stands. Checkpoint with --resume reads the standing wayside.env as env pairs and the standing wayside.memory as the memory document, and checkpoint with --from-env-file reads pairs from a named env file, one pair per line with comment lines and blank lines aside. Pairs declared with --env win over pairs from a file, key by key.

```
wayside --store store restore --target work --overwrite --preserve .git demo 1
wayside --store store checkpoint --state work --resume demo
```

### The content-addressed store

A store can hold a third format, wayside-checkpoint/3, whose payloads stand once in a content-addressed blob store under the store's blobs directory instead of once per checkpoint. Each payload streams into the blob its recorded SHA-256 names, under a two character fan-out, and a finished blob stands read-only at mode 0o444 on Unix and is never rewritten, so two sessions recording the same bytes share one blob and a damaged blob fails every checkpoint that references it. The standing blobs directory is the mark of an initialized store. A checkpoint writes /3 when the store stands initialized or when --v3 is named, and an uninitialized store with no such request writes /1 and /2 exactly as before, and fork writes in the target store's standing format. Restore and rewind place /3 payloads by cloning the blob's extents where the platform offers it, FICLONE on Linux and clonefile on macOS, falling back to a streaming copy, and every placed file is normalized writable, 0o644 or 0o755 when the checkpoint records the executable bit, so a restored database opens read-write and never shares an inode with the store.

Checkpoint also gains filtering on every format path and annotation on the /3 path. Paths named in a .waysideignore file in the state directory and paths named with --ignore are skipped before anything under them is read or refused, so a dependency tree holding a symbolic link never refuses the checkpoint, and a declared database standing under an ignored path refuses as not standing in the recorded tree. On the /3 path, --note records free text of at most 512 characters and --lease-epoch records an opaque lease epoch, both shown by show in the manifest and never reported by compare.

```
wayside --store store checkpoint --state work --v3 --note "before the upgrade" demo
wayside --store store checkpoint --state work --ignore vendor demo
```

### Maintenance and inspection

A store maintains itself through three commands and inspects itself through a widened compare. A writer that stages blobs holds a second lock file, wayside-blobs.lock, in shared mode under the standing store lock, and gc takes both locks exclusive in that order and sweeps the blobs no /3 manifest references, the staging files a killed write left behind, and the fan-out directories left empty, reporting the counts and the bytes it reclaimed and leaving every foreign shape inside blobs standing and reported as untouched. Prune deletes counted checkpoints by slot, one named sequence or all but the newest named count, and a next_sequence record in each session directory keeps a pruned number from ever being assigned again. Sessions lists each session with its checkpoint count and its newest sequence, read from the checkpoint slots alone, so a damaged manifest cannot fail the listing.

Compare judges more than databases on request. With --full it adds the recorded files and env and memory and directories of the two checkpoints, env reported by key and standing and never by value, and two targets joined by a colon compare checkpoints across sessions. Every command also takes --json and prints its result as a JSON document, --version prints the program version with no store named, the store falls back to the WAYSIDE_STORE environment variable when --store is not named, and completions prints a completion script for bash or zsh and takes no --json flag, its output being the script itself.

```
wayside --store store sessions
wayside --store store prune --keep-last 5 demo
wayside --store store gc --dry-run
wayside --store store compare --full demo:3 beta:1
wayside completions bash
```

### The Python binding

The binding wraps the same library for Python callers. It exposes eight operations, checkpoint, restore, rewind, fork, list, show, verify, and compare, returning plain dictionaries of the manifest, list, and comparison facts, and a refusal raises a subclass of WaysideError carrying the same message text the command line prints. The maintenance and widened inspection commands, gc and prune and sessions and the full and cross-session compare, stand on the command line and the Rust library only, so a Python caller's store maintenance stays a command line act. The binding holds no logic of its own, and every rule stays in the Rust library. Build it with maturin from a virtual environment at the repo root, where the root pyproject.toml carries the packaging metadata and the package itself stands at python/wayside with its PEP 561 marker and its strict type stub.

```
python3 -m venv .venv
.venv/bin/pip install maturin
.venv/bin/maturin develop --manifest-path bindings/Cargo.toml
```

The script below records a checkpoint of a small state directory through the library rather than the binary, lists the session, restores the checkpoint, and prints the restored plan. Run it from an empty directory with the environment above active.

```python
from pathlib import Path

import wayside

state = Path("state")
state.mkdir(exist_ok=True)
(state / "plan.txt").write_text("first plan\n")

first = wayside.checkpoint(
    "store", "alpha", "state", env={"MODE": "one"}, memory=b"memory one"
)
print(first["format"])
print(first["sequence"])
print(first["env"])
print([row["sequence"] for row in wayside.list("store", "alpha")])
wayside.restore("store", "alpha", 1, "restored")
print(Path("restored/plan.txt").read_text(), end="")
```

```
wayside-checkpoint/1
1
{'MODE': 'one'}
[1]
first plan
```

## Status

Every operation works today from the command line, and the eight standing operations work from the Python binding. A checkpoint records the files and the empty directories of a session state directory with declared env pairs and a memory document, and a checkpoint that declares database bundles inside the state directory records each bundle as opaque bytes under a two reading consistency check that refuses a bundle whose second reading differs from its first. Restore, rewind, and fork verify every recorded payload against its recorded hash before placing a byte, verify re-reads a checkpoint without writing anything, and compare reports the standing of the databases of two checkpoints from their recorded digests alone, and of their files and env and memory and directories on request.

The limits are stated in the contract and hold in the code. One bundle's standing members may not sum past 268435456 bytes. A bundle's -shm companion is never recorded. Wayside snapshots no database reached through a connection, no file outside the state directory, and no state that lives only inside a running process. It builds no dump or load tooling, no compression, no encryption, and no cross-machine sync, and it runs no daemon and no watcher. A reader written against the wayside-checkpoint/1 format refuses a /2 manifest as corrupt before any byte is placed.

The contract lives in CONTRACT.md. Obligations S1 to S5 stand as the setup record. Obligations WS-1 to WS-10 state the checkpoint store, and WS-11 to WS-19 state the database bundle slice, and WS-20 to WS-24 state the empty directories amendment, and WS-25 states cross-platform path and case safety, sequence slot integrity, durable standard library store locking, and strict bundle verification, and WS-26 to WS-28 state round-trip resume and crash-safe overwrite, and WS-29 to WS-36 state the content-addressed store and Copy-on-Write materialization, and WS-37 to WS-44 state the dual lock, garbage collection, pruning, the sessions listing, the widened comparison, structured output, completions, and the limits of that slice, and WS-45 and WS-46 state the packaging isolation and the public coordinates of the 1.0.0 release and the limits of the packaging slice.

The continuous integration workflow runs the full suite across Linux, macOS, and Windows, an msrv check at the manifest floor, and the Python binding smoke on Linux and across a Python 3.9 and 3.13 matrix on every push and pull request, and the Linux suite and Python binding checks are required on main.

Closed perfection rounds are 100 of 100. A round counts only when a full cycle of work and audit and review and red team and approval has closed, and seeding and setup are not rounds.

The remote seed was verified on 2026-11-02 against the staged seed, and its commit is a9bdc896322b1787d0719d6a76baaf1d91ef8860, a parentless commit holding exactly README.md and LICENSE and .gitignore.

## License

MIT. See [LICENSE](LICENSE).
