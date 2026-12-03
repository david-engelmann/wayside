//! Core checkpoint store logic for wayside.
//!
//! A store is a plain directory. Inside it live a lock file and
//! one directory per session, and inside each session one
//! directory per published checkpoint named by its sequence
//! number. A checkpoint holds a manifest, the payload files it
//! recorded, and the memory document. Every mutating operation
//! holds an exclusive flock on the lock file across the whole
//! read and assign and write and rename, so racing processes
//! cannot reuse a sequence number or interleave a publication. A
//! writer that stages blobs also holds a shared lock on a second
//! lock file at the store root while it stages, and garbage
//! collection holds that file exclusive while it sweeps, so a
//! sweep never runs against a live writer's staging (WS-37). A
//! checkpoint is assembled under a temporary name and renamed
//! into place only when it is complete, and it is never modified
//! afterwards.
//!
//! This crate is the Rust port of the Python implementation that
//! landed Round 1, and it reproduces that behaviour, including
//! the error message texts, which are part of the recorded
//! behaviour. Where the port's mechanisms differ from the Python
//! mechanisms the port amendment in CONTRACT.md names the
//! difference.

pub mod blobs;
pub mod capture;
pub mod envfile;
pub mod errors;
pub mod exchange;
pub mod helpers;
pub mod manifest;
pub mod model;
pub mod operations;
pub mod reader;
pub mod render;
pub mod store;

/// The format name of a manifest that records files, env, and memory.
pub const FORMAT_NAME: &str = "wayside-checkpoint/1";
/// The format name of a manifest that may also record database bundles and empty directories.
pub const FORMAT_V2: &str = "wayside-checkpoint/2";
/// The format name of a manifest whose payloads stand in the content-addressed blob store.
pub const FORMAT_V3: &str = "wayside-checkpoint/3";
/// The largest summed size of the members of one declared
/// database bundle, in bytes (WS-14). Capture reads its bundle
/// twice under the store lock, so an unbounded bundle would be
/// an unbounded lock hold against every other writer.
pub const BUNDLE_BOUND: u64 = 268435456;
const LOCK_NAME: &str = "wayside.lock";
const BLOBS_LOCK_NAME: &str = "wayside-blobs.lock";
const NEXT_SEQUENCE_NAME: &str = "next_sequence";
const SESSIONS_NAME: &str = "sessions";
const CHECKPOINTS_NAME: &str = "checkpoints";
const MANIFEST_NAME: &str = "manifest.json";
const FILES_NAME: &str = "files";
const MEMORY_NAME: &str = "memory.bin";
const BLOBS_NAME: &str = "blobs";
const IGNORE_FILE_NAME: &str = ".waysideignore";
const ENV_FILE_NAME: &str = "wayside.env";
const MEMORY_FILE_NAME: &str = "wayside.memory";
const RESERVED_TOP_LEVEL: [&str; 2] = [ENV_FILE_NAME, MEMORY_FILE_NAME];
const ENV_HEADER: &str =
    "# Written by wayside. Env recorded by the checkpoint, restored as a file.";
const SESSION_MAX: usize = 64;

pub(crate) fn is_reserved_top_level(name: &str) -> bool {
    RESERVED_TOP_LEVEL
        .iter()
        .any(|reserved| name.eq_ignore_ascii_case(reserved))
}

pub use capture::StateTreeReader;
pub use errors::{Error, Result};
#[doc(hidden)]
pub use helpers::path_is_link_or_reparse;
pub use helpers::{py_repr, validate_session_id};
#[doc(hidden)]
pub use manifest::{path_has_windows_hazard, path_is_unsafe};
pub use model::{
    CheckpointInfo, Comparison, DatabaseComparison, DatabaseEntry, DatabaseMember,
    DatabaseStanding, DirectoryComparison, EnvComparison, FileComparison, FileEntry, ForkRef,
    GcReport, Manifest, MemoryComparison, MemoryEntry, PruneReport, SessionInfo,
};
pub use operations::{
    checkpoint, checkpoint_with_databases, checkpoint_with_databases_and_reader,
    checkpoint_with_ingestion, checkpoint_with_options, checkpoint_with_reader,
    compare_checkpoints, compare_checkpoints_full, compare_sessions, fork, gc, list_checkpoints,
    list_sessions, prune, restore, restore_with_options, rewind, rewind_with_options, show,
    verify_checkpoint, verify_checkpoint_strict, CheckpointOptions, IngestSources, PruneSelection,
    RestoreOptions,
};
pub use render::{
    render_checkpoint_json, render_compare_json, render_fork_json, render_gc_json,
    render_list_json, render_manifest, render_prune_json, render_restore_json,
    render_sessions_json, render_verify_json,
};
