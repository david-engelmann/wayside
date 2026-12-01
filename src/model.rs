//! The manifest model, the recorded shape of a checkpoint.

use std::collections::BTreeMap;

/// The memory entry of a manifest.
#[derive(Debug, Clone, PartialEq)]
pub struct MemoryEntry {
    pub sha256: String,
    pub size: i128,
}

/// One recorded file of a manifest.
#[derive(Debug, Clone, PartialEq)]
pub struct FileEntry {
    pub path: String,
    pub sha256: String,
    pub size: i128,
    pub executable: bool,
}

/// The lineage a forked checkpoint records.
#[derive(Debug, Clone, PartialEq)]
pub struct ForkRef {
    pub session: String,
    pub sequence: i128,
}

/// One recorded member of a database bundle, in the shape of a
/// recorded file of wayside-checkpoint/1.
#[derive(Debug, Clone, PartialEq)]
pub struct DatabaseMember {
    pub path: String,
    pub sha256: String,
    pub size: i128,
    pub executable: bool,
}

/// One recorded database of a wayside-checkpoint/2 manifest:
/// its declared path, the digest of its member payload bytes
/// joined in bundle order, and its members in bundle order.
#[derive(Debug, Clone, PartialEq)]
pub struct DatabaseEntry {
    pub path: String,
    pub bundle_sha256: String,
    pub members: Vec<DatabaseMember>,
}

/// A validated checkpoint manifest, in the shape of the
/// wayside-checkpoint formats. The databases list stands empty
/// for every wayside-checkpoint/1 document, and the directories
/// list stands empty for every manifest that records no empty
/// directory.
#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    pub format: String,
    pub session: String,
    pub sequence: i64,
    pub created_at: String,
    pub env: BTreeMap<String, String>,
    pub memory: MemoryEntry,
    pub files: Vec<FileEntry>,
    pub databases: Vec<DatabaseEntry>,
    pub directories: Vec<String>,
    pub lease_epoch: Option<i128>,
    pub note: Option<String>,
    pub forked_from: Option<ForkRef>,
}

/// How one database path stands across a comparison of two
/// checkpoints.
#[derive(Debug, Clone, PartialEq)]
pub enum DatabaseStanding {
    /// Both sides record the path with the same bundle digest.
    Equal,
    /// Both sides record the path with different bundle digests.
    Different,
    /// Only the first sequence records the path.
    OnlyFirst,
    /// Only the second sequence records the path.
    OnlySecond,
}

/// The standing of one database path in a comparison.
#[derive(Debug, Clone, PartialEq)]
pub struct DatabaseComparison {
    pub path: String,
    pub standing: DatabaseStanding,
}

/// The standing of one recorded file in a full comparison
/// (WS-41), judged on the recorded hash and size together,
/// with the executable flag part of the standing only where
/// both sides are /3 records and the flag differs.
#[derive(Debug, Clone, PartialEq)]
pub struct FileComparison {
    pub path: String,
    pub standing: DatabaseStanding,
}

/// The standing of one env key in a full comparison (WS-41),
/// judged on the recorded values. The standing names the key
/// and never a value.
#[derive(Debug, Clone, PartialEq)]
pub struct EnvComparison {
    pub key: String,
    pub standing: DatabaseStanding,
}

/// The standing of the whole memory document in a full
/// comparison (WS-41), judged on its recorded hash and size.
#[derive(Debug, Clone, PartialEq)]
pub struct MemoryComparison {
    pub standing: DatabaseStanding,
}

/// The standing of one recorded directory in a full
/// comparison (WS-41): a fact about the record, which
/// vouches for no stored byte.
#[derive(Debug, Clone, PartialEq)]
pub struct DirectoryComparison {
    pub path: String,
    pub standing: DatabaseStanding,
}

/// The outcome of comparing two checkpoints: the two
/// sessions and the two sequences in the order they were
/// named, one standing per database path recorded on either
/// side, in path order, and, where the comparison ran full
/// (WS-41), the files and env and memory and directories
/// sections beside the databases. A plain comparison names
/// the one session in both session fields and carries the
/// added sections empty, so its model stands as it stood
/// before WS-41 wherever the sections are not read.
#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    pub session: String,
    pub first: i64,
    pub second_session: String,
    pub second: i64,
    pub databases: Vec<DatabaseComparison>,
    pub files: Vec<FileComparison>,
    pub env: Vec<EnvComparison>,
    pub memory: Option<MemoryComparison>,
    pub directories: Vec<DirectoryComparison>,
}

/// The sequence and creation time list reports per checkpoint.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckpointInfo {
    pub sequence: i64,
    pub created_at: String,
}

/// The outcome of one garbage collection (WS-38): the blobs
/// examined in the store, the blobs kept because a /3 manifest
/// references them, the blobs removed, the staging files
/// removed, the bytes reclaimed over the removed blobs and
/// staging files, and the foreign paths inside blobs that
/// stood untouched, in path order.
#[derive(Debug, Clone, PartialEq)]
pub struct GcReport {
    pub examined: u64,
    pub kept: u64,
    pub removed: u64,
    pub staging_removed: u64,
    pub bytes_reclaimed: u64,
    pub foreign: Vec<String>,
}

/// The outcome of one prune (WS-39): the session pruned and
/// the sequences removed, in sequence order.
#[derive(Debug, Clone, PartialEq)]
pub struct PruneReport {
    pub session: String,
    pub removed: Vec<i64>,
}

/// One session of the sessions listing (WS-40): its name, the
/// count of its counted checkpoints, and its newest counted
/// sequence where one stands, all from the sequence slots
/// alone.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionInfo {
    pub name: String,
    pub count: u64,
    pub newest: Option<i64>,
}
