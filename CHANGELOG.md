# Changelog

All notable changes to `wayside` are recorded in this document.

## 1.0.0

First public stable release of `wayside`, the session checkpointing tool for agent sessions, published as `wayside` on crates.io and PyPI and as `ghcr.io/david-engelmann/wayside` on GitHub Container Registry.

### Added

- Cross-platform checkpoint store safety across Linux, macOS, and Windows, with case-collision checks before any byte is placed, Win32 reserved name refusal, durable standard library store locking, and a strict verify that recomputes database bundle digests from verified member bytes.
- Round-trip resume for restored trees, reading env pairs from a named env file or from the standing wayside.env and wayside.memory of a restored tree, and crash-safe overwrite of a populated target with per-entry exchange and repeatable preserved paths that are never touched.
- A content-addressed wayside-checkpoint/3 store whose payloads stand once as read-only blobs under a two character fan-out and deduplicate across checkpoints and sessions, with streaming capture in bounded memory, clone-based materialization where the platform offers it, ignore filtering from a .waysideignore file and --ignore options, and a checkpoint note and an opaque lease epoch recorded on the /3 format alone.
- Store maintenance and widened inspection, with garbage collection sweeping unreferenced blobs under a dual lock, pruning by sequence or by newest count under a next_sequence high-water mark that never reassigns a published number, a sessions listing read from the checkpoint slots alone, cross-session compare targets, and a --full compare judging files and env and memory and directories from the manifests alone with env values never printed.
- Structured --json output on every fact-bearing command, a --version flag printing the manifest version with no store named, the WAYSIDE_STORE environment fallback for the store option, and shell completions for bash and zsh.
- Packaging isolation and release coordinates, with the internal codepoint_scan helper isolated into an unpublished workspace crate so cargo install wayside installs the wayside binary alone, PEP 561 py.typed markers and strict type stubs for the Python surface, cargo-binstall metadata matching the release archives, and a multi-stage non-root container image beside the GitHub release archives and their consolidated SHA256SUMS.txt.
