#!/usr/bin/env bash
# The wayside first run. It records two checkpoints of a small
# synthetic state directory, verifies the second, compares the
# two, and rewinds to the first, all inside a fresh scratch
# directory that it removes when it ends. It expects the
# wayside binary on PATH, for example from cargo build at the
# root of a clone with target/debug put on PATH.
set -euo pipefail

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cd "$work"

mkdir -p state
printf 'first plan\n' > state/plan.txt
printf 'memory one\n' > memory.md
wayside --store store checkpoint --state state --memory memory.md --env MODE=one demo

printf 'second plan\n' > state/plan.txt
wayside --store store checkpoint --state state --memory memory.md --env MODE=two demo

wayside --store store verify demo 2
wayside --store store compare --full demo 1 2
wayside --store store rewind --target rewound demo 1
cat rewound/plan.txt rewound/wayside.env
