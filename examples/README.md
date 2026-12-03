# Examples

Every example runs from a clone inside a throwaway scratch directory and removes it on exit, leaving nothing behind. Every fixture byte is synthetic and written for this repo.

| Example | What it shows | Run it |
| --- | --- | --- |
| [first_run.sh](first_run.sh) | Record two checkpoints of a synthetic state directory, verify the second, run a full compare, and rewind to the first from the command line | `cargo build -q --bin wayside && PATH="$PWD/target/debug:$PATH" bash examples/first_run.sh` |
| [benchmark_cow.rs](benchmark_cow.rs) | Take 50 incremental `wayside-checkpoint/3` checkpoints over a 5.00 MiB synthetic workspace, measure content-addressed deduplication ratio, verify and CoW restore latency, and prune plus garbage collection reclamation using the Rust library | `cargo run --release --example benchmark_cow` |

With `wayside` installed on `PATH`, `examples/first_run.sh` runs directly without setting `PATH`.

The output of `examples/first_run.sh` is identical on every run on Linux and macOS. The storage, blob count, deduplication ratio, and reclaimed byte counts of `examples/benchmark_cow.rs` are deterministic across runs, while its wall-clock latency figures depend on host disk and CPU speed.

See the [operator guide](../docs/GUIDE.md) for the full command walkthrough and [docs/BENCHMARKS.md](../docs/BENCHMARKS.md) for the recorded benchmark methodology and numbers.
