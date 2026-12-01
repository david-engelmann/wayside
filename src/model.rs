//! The manifest model, the recorded shape of a checkpoint.

use std::collections::BTreeMap;

/// The memory entry of a manifest.
#[derive(Debug, Clone, PartialEq)]
pub struct MemoryEntry {
    /// The hex SHA-256 digest of the memory document bytes.
    pub sha256: String,
    /// The size of the memory document in bytes.
    pub size: i128,
}

/// One recorded file of a manifest.
#[derive(Debug, Clone, PartialEq)]
pub struct FileEntry {
    /// The path of the file relative to the state directory.
    pub path: String,
    /// The hex SHA-256 digest of the file bytes.
    pub sha256: String,
    /// The size of the file in bytes.
    pub size: i128,
    /// Whether the record marks the file executable. Only a /3 entry can carry the flag, and an entry without it reads as false.
    pub executable: bool,
}

/// The lineage a forked checkpoint records.
#[derive(Debug, Clone, PartialEq)]
pub struct ForkRef {
    /// The session the fork was taken from.
    pub session: String,
    /// The checkpoint sequence in that session the fork was taken from.
    pub sequence: i128,
}

/// One recorded member of a database bundle, in the shape of a
/// recorded file of wayside-checkpoint/1.
#[derive(Debug, Clone, PartialEq)]
pub struct DatabaseMember {
    /// The path of the member file relative to the state directory.
    pub path: String,
    /// The hex SHA-256 digest of the member bytes.
    pub sha256: String,
    /// The size of the member in bytes.
    pub size: i128,
    /// Whether the record marks the member executable. Only a /3 entry can carry the flag, and an entry without it reads as false.
    pub executable: bool,
}

/// One recorded database of a wayside-checkpoint/2 manifest:
/// its declared path, the digest of its member payload bytes
/// joined in bundle order, and its members in bundle order.
#[derive(Debug, Clone, PartialEq)]
pub struct DatabaseEntry {
    /// The declared path of the bundle main file relative to the state directory.
    pub path: String,
    /// The hex SHA-256 digest of the member payload bytes joined in bundle order.
    pub bundle_sha256: String,
    /// The recorded members of the bundle in bundle order.
    pub members: Vec<DatabaseMember>,
}

/// A validated checkpoint manifest, in the shape of the
/// wayside-checkpoint formats. The databases list stands empty
/// for every wayside-checkpoint/1 document, and the directories
/// list stands empty for every manifest that records no empty
/// directory.
#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    /// The format name the manifest declares, one of the wayside-checkpoint names.
    pub format: String,
    /// The session the checkpoint belongs to.
    pub session: String,
    /// The sequence number of the checkpoint within its session, counting from 1.
    pub sequence: i64,
    /// The instant the checkpoint was recorded, as an ISO 8601 timestamp with its UTC offset.
    pub created_at: String,
    /// The declared env pairs, keyed by name.
    pub env: BTreeMap<String, String>,
    /// The recorded memory document.
    pub memory: MemoryEntry,
    /// The recorded files of the state directory.
    pub files: Vec<FileEntry>,
    /// The recorded database bundles, empty for every /1 manifest.
    pub databases: Vec<DatabaseEntry>,
    /// The recorded directories of the state tree, each one a directory with no
    /// recorded payload at or below it, empty when none were recorded.
    pub directories: Vec<String>,
    /// The opaque lease epoch a /3 checkpoint recorded with --lease-epoch, if any.
    pub lease_epoch: Option<i128>,
    /// The free text note a /3 checkpoint recorded with --note, if any.
    pub note: Option<String>,
    /// The session and sequence this checkpoint was forked from, for the first checkpoint of a forked session.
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
    /// The declared database path.
    pub path: String,
    /// How the path stands across the two checkpoints.
    pub standing: DatabaseStanding,
}

/// The standing of one recorded file in a full comparison
/// (WS-41), judged on the recorded hash and size together,
/// with the executable flag part of the standing only where
/// both sides are /3 records and the flag differs.
#[derive(Debug, Clone, PartialEq)]
pub struct FileComparison {
    /// The recorded file path.
    pub path: String,
    /// How the file stands across the two checkpoints.
    pub standing: DatabaseStanding,
}

/// The standing of one env key in a full comparison (WS-41),
/// judged on the recorded values. The standing names the key
/// and never a value.
#[derive(Debug, Clone, PartialEq)]
pub struct EnvComparison {
    /// The env key, never its value.
    pub key: String,
    /// How the key stands across the two checkpoints.
    pub standing: DatabaseStanding,
}

/// The standing of the whole memory document in a full
/// comparison (WS-41), judged on its recorded hash and size.
#[derive(Debug, Clone, PartialEq)]
pub struct MemoryComparison {
    /// How the memory document stands across the two checkpoints.
    pub standing: DatabaseStanding,
}

/// The standing of one recorded directory in a full
/// comparison (WS-41): a fact about the record, which
/// vouches for no stored byte.
#[derive(Debug, Clone, PartialEq)]
pub struct DirectoryComparison {
    /// The recorded directory path.
    pub path: String,
    /// How the directory stands across the two checkpoints.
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
    /// The session of the first checkpoint named.
    pub session: String,
    /// The sequence of the first checkpoint named.
    pub first: i64,
    /// The session of the second checkpoint named, the same as session in a plain comparison.
    pub second_session: String,
    /// The sequence of the second checkpoint named.
    pub second: i64,
    /// One standing per database path recorded on either side, in path order.
    pub databases: Vec<DatabaseComparison>,
    /// The file standings of a full comparison, empty in a plain one.
    pub files: Vec<FileComparison>,
    /// The env key standings of a full comparison, empty in a plain one.
    pub env: Vec<EnvComparison>,
    /// The memory standing of a full comparison, absent in a plain one.
    pub memory: Option<MemoryComparison>,
    /// The directory standings of a full comparison, empty in a plain one.
    pub directories: Vec<DirectoryComparison>,
}

/// The sequence and creation time list reports per checkpoint.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckpointInfo {
    /// The checkpoint sequence.
    pub sequence: i64,
    /// The instant the checkpoint was recorded, as its manifest states it.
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
    /// The count of blobs examined in the store.
    pub examined: u64,
    /// The count of blobs kept because a /3 manifest references them.
    pub kept: u64,
    /// The count of unreferenced blobs removed, or that a dry run would remove.
    pub removed: u64,
    /// The count of staging files removed, or that a dry run would remove.
    pub staging_removed: u64,
    /// The bytes reclaimed over the removed blobs and staging files, or that a
    /// dry run would reclaim.
    pub bytes_reclaimed: u64,
    /// The foreign paths inside blobs that stood untouched, in path order.
    pub foreign: Vec<String>,
}

/// The outcome of one prune (WS-39): the session pruned and
/// the sequences removed, in sequence order.
#[derive(Debug, Clone, PartialEq)]
pub struct PruneReport {
    /// The session pruned.
    pub session: String,
    /// The sequences removed, in sequence order.
    pub removed: Vec<i64>,
}

/// One session of the sessions listing (WS-40): its name, the
/// count of its counted checkpoints, and its newest counted
/// sequence where one stands, all from the sequence slots
/// alone.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionInfo {
    /// The session name.
    pub name: String,
    /// The count of counted checkpoints in the session.
    pub count: u64,
    /// The newest counted sequence, absent when the session has none.
    pub newest: Option<i64>,
}
