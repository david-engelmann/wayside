# Benchmarks

This page records real Copy-on-Write content-addressed deduplication, restore, verification, pruning, and garbage collection measurements from [examples/benchmark_cow.rs](../examples/benchmark_cow.rs).

## Reproduction

Run the release benchmark from the root of a clone.

```sh
cargo run --release --example benchmark_cow
```

The benchmark writes only deterministic synthetic data inside a throwaway scratch directory and deletes that directory on exit.

## Methodology

The workload simulates an agent working inside a multi-megabyte workspace over 50 consecutive `wayside-checkpoint/3` checkpoints.

- Workspace size is 50 files totaling 5,242,900 bytes (5.00 MiB), split into 30 synthetic source files (`src/module_00.rs` through `src/module_29.rs`) and 20 synthetic binary data shards (`data/shard_00.dat` through `data/shard_19.dat`), each 104,858 bytes with unique deterministic content so no two initial files collide on SHA-256.
- Checkpoint 1 captures the initial 5.00 MiB workspace with a 33 byte memory summary.
- Checkpoints 2 through 50 each overwrite 2 workspace files with fresh deterministic bytes and update the 33 byte memory summary, yielding 50 checkpoints totaling 262,146,650 logical payload bytes (250.00 MiB).
- Physical storage is measured by recursively walking `<store>/blobs` and summing the exact on-disk byte lengths of all regular blob files, alongside total store bytes including all 50 JSON manifests.
- `verify --strict` runs 5 times against checkpoint 50, reading and re-hashing every payload blob from disk.
- `restore` runs 5 times from checkpoint 50 into 5 fresh target directories, verifying every payload before materializing via platform extent cloning (`clonefile` on macOS, `FICLONE` on Linux) and normalizing file permissions.
- `prune --keep-last 5` removes checkpoints 1 through 45, followed by `gc` sweeping all unreferenced blobs and re-measuring `<store>/blobs`.

## Measured results

Captured with `cargo run --release --example benchmark_cow` on macOS aarch64 (APFS with `clonefile`).

### Storage and deduplication

| Metric | Measured value |
| --- | --- |
| Single workspace payload | 5,242,900 bytes (5.00 MiB across 50 files) |
| Total logical payload across 50 checkpoints | 262,146,650 bytes (250.00 MiB) |
| Physical `blobs/` bytes on disk | 15,520,634 bytes (14.80 MiB across 198 blobs) |
| Total store bytes including 50 manifests | 15,919,828 bytes (15.18 MiB) |
| Payload deduplication ratio | 16.89x |
| Payload space saved | 94.08% |

The blob count matches the deterministic workload exactly, with 50 initial file blobs, 98 modified file blobs across 49 incremental steps, and 50 distinct memory document blobs.

### Latency and throughput

| Operation | Median | Mean | Min | Throughput |
| --- | --- | --- | --- | --- |
| Checkpoint 1 (cold, 51 new blobs) | 793.77 ms | 793.77 ms | 793.77 ms | 6.30 MiB/s |
| Checkpoints 2..=50 (incremental, 2 modified files) | 354.58 ms | 394.74 ms | n/a | n/a |
| `verify --strict` on checkpoint 50 (n=5) | 18.30 ms | 20.08 ms | 17.61 ms | 273.2 MiB/s |
| `restore` CoW on checkpoint 50 (n=5) | 33.80 ms | 34.13 ms | 31.42 ms | 147.9 MiB/s |

Each incremental checkpoint streams and hashes the full 5.00 MiB state tree into temporary staging files to compute SHA-256 addresses, discards the 48 staging files whose blobs already stand at their address without overwriting or verifying standing blobs, commits only the 2 new file blobs and 1 memory blob, and publishes the manifest atomically. Each `restore` verifies every recorded SHA-256 digest before cloning extents into the target directory.

### Prune and garbage collection

| Operation | Result | Latency |
| --- | --- | --- |
| `prune --keep-last 5` | Removed 45 checkpoints | 16.66 ms |
| `gc` | Examined 198 blobs, kept 63, removed 135 blobs and 0 staging files | 327.77 ms |
| Bytes reclaimed by `gc` | 9,438,705 bytes (9.00 MiB) | n/a |
| Post-GC `blobs/` bytes on disk | 6,081,929 bytes (5.80 MiB across 63 blobs) | n/a |

After pruning to the newest 5 checkpoints, `gc` retains the 50 live file blobs of checkpoint 50, the 8 superseded file blobs still referenced by checkpoints 46 through 49, and the 5 memory blobs of those checkpoints, reclaiming the other 90 file blobs and 45 memory blobs cleanly.
