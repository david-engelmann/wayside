# Operator guide

This guide covers day-to-day agent session checkpointing with wayside, from content-addressed captures and crash-safe overwrites to store maintenance, exit codes, and the Python binding. Every store command takes `--store <path>` before the subcommand, or reads the store path from the `WAYSIDE_STORE` environment variable when `--store` is omitted, while `completions`, `--help`, and `--version` take no store option. Every fact-bearing command also accepts `--json` for structured output.

## Recording checkpoints

A checkpoint snapshots one session state directory together with declared environment pairs, an optional memory document, and any declared database bundles. Each published checkpoint receives the next positive sequence number for its session under an exclusive store lock.

### Content-addressed v3 format and annotations

Pass `--v3` on the first checkpoint to initialize a store in the `wayside-checkpoint/3` format. Once `<store>/blobs` stands in the store, every later checkpoint and fork in that store writes in `wayside-checkpoint/3` automatically. Identical file, database member, and memory payloads stand once under a two character SHA-256 fan-out, read-only at mode `0o444` on Unix, and never duplicate across checkpoints or sessions.

On the `/3` format path, `--note` attaches up to 512 characters of operator context and `--lease-epoch` records an opaque integer lease epoch such as one issued by `dibs`. Both appear in `show` output and are ignored by `compare`. Naming either option also requests `/3` automatically.

```sh
wayside --store store checkpoint \
  --state work \
  --memory memory.md \
  --env MODE=agent \
  --v3 \
  --note "before schema migration" \
  --lease-epoch 4 \
  demo
```

### Ignoring dependency trees and build output

A `.waysideignore` file at the root of the state directory and repeatable `--ignore <path>` flags skip matching paths before capture reads or refuses anything under them. That lets a worktree hold build output or dependency trees containing symbolic links without refusing the checkpoint. A declared `--database` standing under an ignored path is refused because its bytes would not stand in the recorded tree.

```sh
printf 'node_modules\ntarget\n' > work/.waysideignore
wayside --store store checkpoint --state work --ignore .venv --v3 demo
```

### Resuming from a restored tree and env files

Restoring a checkpoint writes the recorded environment pairs to `wayside.env` and the memory document to `wayside.memory` inside the target directory unless `--env-out` or `--memory-out` redirects them outside the tree. To checkpoint a restored tree again without re-supplying those files by hand, pass `--resume`. Wayside ingests the standing `wayside.env` and `wayside.memory` instead of refusing them as reserved top-level names.

Pass `--from-env-file <path>` to load `KEY=VALUE` pairs from an external env file, skipping blank lines and `#` comment lines. When combined with `--resume`, `--from-env-file` replaces a standing `wayside.env` whole while `--resume` still ingests `wayside.memory` unless `--memory` is named, and explicit `--env` pairs override the chosen file source key by key.

```sh
wayside --store store checkpoint \
  --state work \
  --from-env-file work/.env.switchyard \
  --ignore .env.switchyard \
  --env STEP=2 \
  --resume \
  demo
```

## Restoring, overwriting, forking, and rewinding

Every materialization reads and verifies every recorded SHA-256 digest and byte length before placing a single byte in the target. On a `wayside-checkpoint/3` store, payloads materialize by platform extent cloning where supported (`clonefile` on macOS and `FICLONE` on Linux), falling back to a streaming copy, and every restored file is normalized writable (`0o644`, or `0o755` when the manifest marks it executable) so restored databases and scripts open cleanly without sharing an inode with the blob store.

### Crash-safe overwrite with preserved paths

By default `restore` and `rewind` require a target directory that does not exist or stands empty. Pass `--overwrite` to replace a populated working tree in two phases. Wayside stages and verifies the entire restored tree beside the target first, exchanges entries one by one using a kernel-atomic swap where available or a rollback backup where not, and removes stale entries only after every exchange succeeds.

Pass `--preserve <path>` repeatably to keep live entries untouched across an overwrite, such as a worktree's `.git` directory or its furnished `.env.switchyard` file. A preserved path always keeps its standing copy over any recorded entry at that path.

```sh
wayside --store store restore \
  --target work \
  --overwrite \
  --preserve .git \
  --preserve .env.switchyard \
  demo 1
```

### Forking and rewinding

Use `fork` to branch a new session from any published checkpoint. The forked checkpoint takes sequence 1 for a fresh session, or the `next_sequence` high-water mark if the target session was previously pruned empty, and records `forked_from` naming the source session and sequence.

Use `rewind` to materialize a checkpoint strictly earlier than the session's newest checkpoint. Naming the newest sequence refuses so callers cannot mistake a no-op restore for a rollback. `rewind` accepts the same `--overwrite`, `--preserve`, `--env-out`, and `--memory-out` options as `restore`.

```sh
wayside --store store fork demo 1 experiment
wayside --store store rewind --target work --overwrite --preserve .git demo 1
```

## Verification and comparison

### Strict verification

`verify` reads the manifest and re-hashes every recorded file, database member, and memory document without writing to disk. Adding `--strict` also recomputes each declared database bundle's `bundle_sha256` from its verified member bytes in bundle order and fails with a corrupt checkpoint error if the recorded bundle digest disagrees.

```sh
wayside --store store verify --strict demo 2
```

### Full and cross-session comparison

Plain `compare` reports the standing of declared database bundles between two sequences of one session from recorded digests alone. Passing `--full` adds recorded files, environment keys, the memory document, and empty directories. Environment entries report key names and standing only and never print secret values.

Join session and sequence with a colon (`<session>:<sequence>`) to compare checkpoints across two different sessions, such as a main session and a fork.

```sh
wayside --store store compare --full demo 1 2
wayside --store store compare --full demo:2 experiment:1
```

## Store maintenance

### Listing sessions

`sessions` prints each session in the store with its counted checkpoint count and its newest sequence, reading the checkpoint directory slots alone so a single damaged manifest cannot block inventorying the store.

```sh
wayside --store store sessions
```

### Pruning old checkpoints

`prune` deletes counted checkpoints from one session, selecting either one explicit sequence with `--sequence <n>` or everything older than the newest count with `--keep-last <n>`. A `next_sequence` high-water mark stored per session ensures pruned sequence numbers are never reassigned.

```sh
wayside --store store prune --sequence 1 demo
wayside --store store prune --keep-last 5 demo
```

### Garbage collecting unreferenced blobs

Pruning removes checkpoint manifests and `/1` or `/2` payloads immediately, while `/3` blobs remain in `<store>/blobs` until `gc` sweeps them. Every writer that stages blobs holds `wayside-blobs.lock` shared under the store lock, and `gc` acquires both locks exclusively in order before sweeping unreferenced blobs, leftover staging files, and empty fan-out directories. Foreign files inside `blobs` stay untouched and are reported by path. Pass `--dry-run` to preview reclaimed counts and bytes without deleting anything.

```sh
wayside --store store gc --dry-run
wayside --store store gc
```

## Exit codes

| Exit | Meaning |
| --- | --- |
| `0` | The operation succeeded |
| `1` | A runtime refusal, such as a database changing between its two capture reads, a symlink or non-regular file in the state tree, a reserved top-level file without `--resume`, or an I/O write failure |
| `2` | An invalid session name or sequence, a missing session or checkpoint, a corrupt manifest or payload, an invalid or populated restore target without `--overwrite`, or a command line parse error |

Store and runtime failures print one error line to stderr, while command line parse errors print usage text and the error line, both with no traceback.

## Python API

The `wayside` Python package wraps the same Rust library and ships a PEP 561 `py.typed` marker and strict stub at [python/wayside/__init__.pyi](../python/wayside/__init__.pyi). It exposes eight operations, `checkpoint`, `restore`, `rewind`, `fork`, `list`, `show`, `verify`, and `compare`, returning typed plain dictionaries. Store maintenance (`sessions`, `prune`, `gc`) and widened comparisons (`--full` and cross-session targets) stand on the command line and Rust library only.

Every refusal raises a subclass of `wayside.WaysideError` (`RefusalError`, `InvalidNameError`, `NotFoundError`, `CorruptError`, or `TargetError`) carrying the same message text printed by the command line.

```python
import wayside

manifest = wayside.checkpoint(
    "store",
    "demo",
    "state",
    env={"MODE": "agent"},
    memory=b"step 1\n",
    databases=["data/app.db"],
)
wayside.verify("store", "demo", manifest["sequence"])
wayside.fork("store", "demo", manifest["sequence"], "branch-a")
wayside.restore("store", "branch-a", 1, "restored")
```
