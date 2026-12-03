# Wayside documentation

Start with the first run in the [README](../README.md), then pick the page that matches the job. [CONTRACT.md](../CONTRACT.md) is the specification, and where any other page and the contract differ, the contract wins.

| Page | Read it when |
| --- | --- |
| [GUIDE.md](GUIDE.md) | You are wiring checkpoint, resume, overwrite, ignore rules, verification, pruning, garbage collection, exit codes, or the Python binding into an agent workflow |
| [BENCHMARKS.md](BENCHMARKS.md) | You want the Copy-on-Write content-addressed deduplication ratio, restore and verify latency, and garbage collection numbers with the reproduction command |
| [../examples/README.md](../examples/README.md) | You want runnable examples for the command line and the Rust library |
| [../README.md](../README.md) | You want installation routes, the scope table, the command tour, and the repo status |
| [../CONTRACT.md](../CONTRACT.md) | You need the exact obligations behind a behaviour, including the manifest formats, locking rules, and limits |
| [../ROADMAP.md](../ROADMAP.md) | You want the fleet boundary and the slices that landed for v1.0.0 |
| [../CHANGELOG.md](../CHANGELOG.md) | You want the release notes |
| [../python/wayside/__init__.pyi](../python/wayside/__init__.pyi) | You need the typed signatures and TypedDict shapes of the Python package |

The command line also documents itself through `wayside --help` and `wayside <command> --help`, and the Rust API reference builds from a clone with `cargo doc -p wayside --no-deps --open`.
