//! The operations, checkpoint and restore and rewind and fork and the readers.

use crate::blobs::{
    blobs_dir, copy_file_plain, manifest_is_v3, materialize_blob, store_is_v3_initialized,
    BlobWriter, STREAM_CHUNK,
};
use crate::capture::{
    bound_error, bundle_names, changed_during_capture, join_rel, new_manifest, new_manifest_v3,
    publish, publish_v3, read_bundle_pass, read_ignore_rules, read_state_tree, readings_agree,
    temporary_hex, validate_declarations, write_entries, StateTreeReader,
};
use crate::envfile::read_env_file;
use crate::errors::{CapturedBundle, Error, Result, WalkedFile};
use crate::exchange::exchange_entries;
use crate::helpers::{
    hex_lowercase, path_is_link_or_reparse, py_repr, sha256_hex, validate_env, validate_sequence,
    validate_session_id,
};
use crate::manifest::path_is_unsafe;
use crate::model::{
    CheckpointInfo, Comparison, DatabaseComparison, DatabaseEntry, DatabaseMember,
    DatabaseStanding, DirectoryComparison, EnvComparison, FileComparison, FileEntry, ForkRef,
    GcReport, Manifest, MemoryComparison, MemoryEntry, PruneReport, SessionInfo,
};
use crate::store::{
    advance_mark, assign_sequence, check_session_links, create_checkpoints_dir, derived_sequence,
    load_manifest, locked, locked_blobs, no_checkpoint, now_isoformat, published_sequences,
    read_mark, read_verified, read_verified_paths, require_session, sequence_slots,
    sessions_census, verify_payloads, write_mark,
};
use crate::{BUNDLE_BOUND, ENV_FILE_NAME, ENV_HEADER, FORMAT_V3, MEMORY_FILE_NAME};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The ingestion sources of WS-26: one env file a caller
/// names to be read as env pairs, and the resume flag that
/// reads a standing wayside.env and wayside.memory in the
/// state directory as the tree's env file and memory
/// document. The default carries neither source, which is the
/// standing checkpoint exactly.
#[derive(Clone, Copy, Default)]
pub struct IngestSources<'a> {
    /// The env file to read as env pairs, if one is named.
    pub env_file: Option<&'a Path>,
    /// Whether standing generated files in the state
    /// directory are ingested instead of refused.
    pub resume: bool,
}

/// The v3 options of WS-29 to WS-34: the v3 request, the
/// ignore paths of WS-33, and the note and lease epoch of
/// WS-34. The default carries none of them, which is the
/// standing checkpoint exactly, and every standing wrapper
/// passes the default, so a caller that names no option
/// writes byte for byte what the landed checkpoint writes
/// on a store that does not stand initialized.
#[derive(Clone, Default)]
pub struct CheckpointOptions {
    /// Whether this call requests a wayside-checkpoint/3
    /// checkpoint whether or not the store stands
    /// initialized (WS-29).
    pub v3: bool,
    /// The ignore paths named for this capture, composing
    /// by union with the state directory's .waysideignore
    /// (WS-33).
    pub ignore: Vec<String>,
    /// The checkpoint note to record, at most 512
    /// characters (WS-34). Naming one is a v3 request.
    pub note: Option<String>,
    /// The dibs lease epoch to record opaquely (WS-34).
    /// Naming one is a v3 request.
    pub lease_epoch: Option<i128>,
}

/// Record a new checkpoint under the v3 options of WS-29
/// to WS-34, with the ingestion sources of WS-26 and any
/// declared database bundles riding the same call. On a
/// store that stands initialized, or where an option
/// requests v3, the checkpoint is written as
/// wayside-checkpoint/3 with its payloads in the blob
/// store. Anywhere else it is written byte for byte as the
/// standing checkpoint writes.
#[allow(clippy::too_many_arguments)]
pub fn checkpoint_with_options(
    store: &Path,
    session: &str,
    state_dir: &Path,
    env: Option<&BTreeMap<String, String>>,
    memory: Option<&[u8]>,
    databases: &[String],
    sources: IngestSources<'_>,
    options: CheckpointOptions,
) -> Result<Manifest> {
    checkpoint_inner(
        store,
        session,
        state_dir,
        env,
        memory,
        databases,
        &StateTreeReader::new(),
        sources,
        options,
    )
}

/// Record a new checkpoint of the session from the state
/// directory. The state tree and the declared env pairs and
/// the memory document are read and checked before the lock is
/// taken, and the sequence number is then assigned and the
/// checkpoint published while the store lock is held, so the
/// read that decides the number can never be stale.
pub fn checkpoint(
    store: &Path,
    session: &str,
    state_dir: &Path,
    env: Option<&BTreeMap<String, String>>,
    memory: &[u8],
) -> Result<Manifest> {
    checkpoint_with_reader(
        store,
        session,
        state_dir,
        env,
        memory,
        &StateTreeReader::new(),
    )
}

/// Checkpoint through a named state tree reader, the seam the
/// walk error pins stage through.
pub fn checkpoint_with_reader(
    store: &Path,
    session: &str,
    state_dir: &Path,
    env: Option<&BTreeMap<String, String>>,
    memory: &[u8],
    reader: &StateTreeReader,
) -> Result<Manifest> {
    checkpoint_inner(
        store,
        session,
        state_dir,
        env,
        Some(memory),
        &[],
        reader,
        IngestSources::default(),
        CheckpointOptions::default(),
    )
}

/// Record a new checkpoint with the ingestion sources of
/// WS-26. The env pairs compose per seat with the precedence
/// of the obligation, explicit pairs over a named env file
/// over a standing wayside.env, and a named memory document
/// over a standing wayside.memory, and a memory of None names
/// no document, so the standing document or the empty default
/// stands. Declared databases ride the same call, so one
/// checkpoint can carry every source at once.
pub fn checkpoint_with_ingestion(
    store: &Path,
    session: &str,
    state_dir: &Path,
    env: Option<&BTreeMap<String, String>>,
    memory: Option<&[u8]>,
    databases: &[String],
    sources: IngestSources<'_>,
) -> Result<Manifest> {
    checkpoint_inner(
        store,
        session,
        state_dir,
        env,
        memory,
        databases,
        &StateTreeReader::new(),
        sources,
        CheckpointOptions::default(),
    )
}

/// Record a new checkpoint declaring database bundles
/// (WS-11). Each declared path names a file inside the state
/// directory whose bundle is captured under the consistency
/// proof of WS-13. The checkpoint is recorded in
/// wayside-checkpoint/2 when it declares a database or records
/// an empty directory, and in wayside-checkpoint/1 otherwise
/// (WS-21). With no declaration the call writes byte for byte
/// what the landed checkpoint writes.
pub fn checkpoint_with_databases(
    store: &Path,
    session: &str,
    state_dir: &Path,
    env: Option<&BTreeMap<String, String>>,
    memory: &[u8],
    databases: &[String],
) -> Result<Manifest> {
    checkpoint_inner(
        store,
        session,
        state_dir,
        env,
        Some(memory),
        databases,
        &StateTreeReader::new(),
        IngestSources::default(),
        CheckpointOptions::default(),
    )
}

/// Checkpoint with declared databases through a named state
/// tree reader, the seam the bundle pins stage through.
pub fn checkpoint_with_databases_and_reader(
    store: &Path,
    session: &str,
    state_dir: &Path,
    env: Option<&BTreeMap<String, String>>,
    memory: &[u8],
    databases: &[String],
    reader: &StateTreeReader,
) -> Result<Manifest> {
    checkpoint_inner(
        store,
        session,
        state_dir,
        env,
        Some(memory),
        databases,
        reader,
        IngestSources::default(),
        CheckpointOptions::default(),
    )
}

#[allow(clippy::too_many_arguments)]
fn checkpoint_inner(
    store: &Path,
    session: &str,
    state_dir: &Path,
    env: Option<&BTreeMap<String, String>>,
    memory: Option<&[u8]>,
    declared: &[String],
    reader: &StateTreeReader,
    sources: IngestSources<'_>,
    options: CheckpointOptions,
) -> Result<Manifest> {
    validate_session_id(session)?;
    // The note bound of WS-34, judged before any byte is
    // copied: a note past 512 characters refuses the
    // checkpoint outright, naming the bound.
    if let Some(note) = &options.note {
        if note.chars().count() > 512 {
            return Err(Error::wayside(
                "the checkpoint note is longer than 512 characters,                  and a note names at most 512 characters"
                    .to_string(),
            ));
        }
    }
    // Naming a note or a lease epoch is a v3 request for the
    // call (WS-34), as the v3 option itself is (WS-29).
    let v3_requested = options.v3 || options.note.is_some() || options.lease_epoch.is_some();
    // The ingestion of WS-26, before the walk and before the
    // lock, so a file refusal consumes no sequence exactly as
    // every capture refusal stands. A named env file is read
    // whole. Under resume, a standing wayside.env that is a
    // regular file and not a link is read as the tree's env
    // file, and a standing wayside.memory of the same shape is
    // read as the memory document when no document is named.
    // Any other shape at those names is left standing for the
    // walk to refuse under WS-1, and a state directory that
    // does not stand is left for the standing refusal below.
    let mut file_env: BTreeMap<String, String> = BTreeMap::new();
    if let Some(env_path) = sources.env_file {
        file_env = read_env_file(env_path, &env_path.display().to_string())?;
    } else if sources.resume && state_dir.is_dir() {
        let standing = state_dir.join(ENV_FILE_NAME);
        if standing.is_file() && !path_is_link_or_reparse(&standing) {
            file_env = read_env_file(&standing, &standing.display().to_string())?;
        }
    }
    let mut standing_memory: Option<Vec<u8>> = None;
    if sources.resume && memory.is_none() && state_dir.is_dir() {
        let standing = state_dir.join(MEMORY_FILE_NAME);
        if standing.is_file() && !path_is_link_or_reparse(&standing) {
            standing_memory = Some(fs::read(&standing).map_err(|exc| {
                Error::wayside(format!(
                    "the memory document at {} cannot be read, {exc}",
                    standing.display()
                ))
            })?);
        }
    }
    // Composition per seat, explicit over file over standing,
    // with the composed pairs validated once, at the seat the
    // declared pairs were validated at before this slice.
    let mut env_map = file_env;
    if let Some(explicit) = env {
        for (key, value) in explicit {
            env_map.insert(key.clone(), value.clone());
        }
    }
    validate_env(&env_map)?;
    let memory: &[u8] = match memory {
        Some(named) => named,
        None => standing_memory.as_deref().unwrap_or(&[]),
    };
    let declared = validate_declarations(declared)?;
    if !state_dir.is_dir() {
        return Err(Error::wayside(format!(
            "the state directory at {} does not exist or is not a directory",
            state_dir.display()
        )));
    }
    // The ignore rules of WS-33, read before the walk: the
    // paths the caller named and the state directory's own
    // .waysideignore, composing by union.
    let ignore_rules = read_ignore_rules(state_dir, &options.ignore)?;
    // A v3 capture retains no walked bytes, streaming every
    // payload into its blob instead (WS-30). The retention
    // follows the same standing the write below follows, the
    // request in the call or the store's initialization, and
    // initialization is never undone, so a capture that
    // retains nothing is always written as /3.
    let retain_bytes = !(v3_requested || store_is_v3_initialized(store));
    let (mut walked, walked_directories) = read_state_tree(
        state_dir,
        reader,
        sources.resume,
        &ignore_rules,
        retain_bytes,
    )?;
    // Standing and bound validation against the walked list:
    // each declared path must name a regular file the walk
    // read, and the standing members of each bundle must sum
    // within the bound, all before the lock is taken.
    let mut walked_index: BTreeMap<&str, &WalkedFile> = BTreeMap::new();
    for file in &walked {
        walked_index.entry(file.path.as_str()).or_insert(file);
    }
    let mut member_paths: BTreeSet<String> = BTreeSet::new();
    let mut shm_paths: BTreeSet<String> = BTreeSet::new();
    for rel in &declared {
        if !walked_index.contains_key(rel.as_str()) {
            return Err(Error::wayside(format!(
                "the declared database path {rel} does not name a regular \
                 file standing in the state directory"
            )));
        }
        let mut total: u128 = 0;
        for name in bundle_names(rel) {
            if let Some(file) = walked_index.get(name.as_str()) {
                total += file.size as u128;
                member_paths.insert(name);
            }
        }
        if total > BUNDLE_BOUND as u128 {
            return Err(bound_error(rel));
        }
        shm_paths.insert(format!("{rel}-shm"));
        let (rel_parent, rel_name) = rel.rsplit_once('/').unwrap_or(("", rel.as_str()));
        let wal_name = format!("{rel_name}-wal");
        let journal_name = format!("{rel_name}-journal");
        let shm_name = format!("{rel_name}-shm");
        for file in &walked {
            let seen = &file.path;
            let (seen_parent, seen_name) = seen.rsplit_once('/').unwrap_or(("", seen.as_str()));
            if seen_parent != rel_parent {
                continue;
            }
            if seen_name.eq_ignore_ascii_case(&shm_name) {
                shm_paths.insert(seen.clone());
            } else if (seen_name.eq_ignore_ascii_case(&wal_name) && seen_name != wal_name)
                || (seen_name.eq_ignore_ascii_case(&journal_name) && seen_name != journal_name)
            {
                return Err(Error::wayside(format!(
                    "the state directory holds {seen} beside the declared database \
                     {rel}, whose sidecars must use lowercase -wal or -journal"
                )));
            }
        }
    }
    // The walked copies of the bundle member bytes and of the
    // -shm companions are never read again. The two pass proof
    // below reads every member fresh from the state tree, and
    // the payload set built after the proof drops both kinds
    // from the walked list unexamined. The validation above
    // has already taken every length it needs from them, so
    // their buffers are released here, before the lock, and a
    // capture's peak no longer holds the walked copy of a
    // bundle beside the two readings of its proof (WS-A4).
    for file in &mut walked {
        if member_paths.contains(&file.path) || shm_paths.contains(&file.path) {
            file.data = Vec::new();
        }
    }
    let _lock = locked(store)?;
    check_session_links(store, session)?;
    // Whether this write stands as a /3 write (WS-29), the
    // request in the call or the store's initialization,
    // judged again under the lock at the seat the write
    // branches on, so the proof below and the write follow
    // one standing.
    let write_v3 = v3_requested || store_is_v3_initialized(store);
    // The dual lock of WS-37: a /3 write additionally holds
    // the blobs lock in shared mode from here, before its
    // first blob staging, until this call returns after
    // publication, so a garbage collection holding the blobs
    // lock exclusive never sweeps a live writer's staging. A
    // /1 or /2 write stages no blobs and takes no second lock.
    let _blobs_lock = if write_v3 {
        Some(locked_blobs(store, true)?)
    } else {
        None
    };
    // The two pass proof of WS-13, under the store lock: read
    // every bundle twice and refuse a bundle whose readings
    // disagree, before any sequence is assigned. The proof
    // runs on the /1 and /2 path alone, because on the /3
    // path its two readings are the streaming passes of the
    // bracket in capture_bundle_v3 (WS-30), which stream-hash
    // each member on either side of its disk copy into its
    // blob, so a /3 capture holds no whole member in memory
    // and reads each member only through the bracket.
    let mut bundles: Vec<CapturedBundle> = Vec::new();
    if !write_v3 {
        for rel in &declared {
            let first = read_bundle_pass(state_dir, rel, reader)?;
            let second = read_bundle_pass(state_dir, rel, reader)?;
            let first_hashes: Vec<String> =
                first.iter().map(|(_, data)| sha256_hex(data)).collect();
            if !readings_agree(&first, &first_hashes, &second) {
                return Err(changed_during_capture(rel));
            }
            bundles.push((rel.clone(), first, first_hashes));
        }
    }
    create_checkpoints_dir(store, session)?;
    // Assignment under the high-water mark of WS-39: the
    // greater of the mark and the standing derivation, the
    // mark advancing as the publication of the assigned
    // value completes under the lock this call still holds.
    let sequence = assign_sequence(store, session, "the checkpoint")?;
    // The v3 write of WS-29: where the call requests v3 or
    // the store stands initialized, the checkpoint is written
    // as wayside-checkpoint/3 with its payloads in the blob
    // store, and the standing write below never runs.
    if write_v3 {
        let manifest = write_checkpoint_v3(
            store,
            session,
            state_dir,
            reader,
            &env_map,
            memory,
            &walked,
            &declared,
            &member_paths,
            &shm_paths,
            &walked_directories,
            sequence,
            &options,
        )?;
        // The mark advances as the publication completes,
        // under the lock this call still holds (WS-39).
        advance_mark(store, session, sequence)?;
        return Ok(manifest);
    }
    if !retain_bytes {
        // The walk retained nothing because the store stood
        // initialized when it ran, and the store no longer
        // stands initialized, so the bytes this write would
        // publish were never read. Refuse rather than publish
        // a checkpoint of unread bytes.
        return Err(Error::wayside(format!(
            "the store at {} changed shape during capture, \
             so the checkpoint is refused",
            store.display()
        )));
    }
    // Recording is single: bundle member paths leave the file
    // list and the member bytes ride in the payload set once,
    // and the -shm companion of a declared database is left
    // out of the recording entirely. The manifest is built
    // from the payload set before the member bytes join it,
    // so the file list and the payload set share one copy of
    // the walked bytes.
    let mut payloads: Vec<(String, Vec<u8>)> = walked
        .into_iter()
        .filter(|file| !member_paths.contains(&file.path) && !shm_paths.contains(&file.path))
        .map(|file| (file.path, file.data))
        .collect();
    // The recorded directories of WS-20: a walked directory is
    // recorded exactly when no recorded payload stands at or
    // below it, and the recorded payloads are the file entries
    // of the manifest and the members of its bundles, so the
    // judgement runs on the payload set and the member set,
    // with the -shm companions already out of both. The
    // payload set stands in path order here, the walked
    // entries sorted and the filter above preserving their
    // order, and the member set is a BTreeSet, so each
    // judgement is decided by the first payload at or after
    // the directory's prefix and the first member at or
    // after it: if neither carries the prefix, no later one
    // does (WS-A36). The standing form scanned both sets
    // for every directory.
    let recorded_directories: Vec<String> = walked_directories
        .iter()
        .filter(|directory| {
            let prefix = format!("{directory}/");
            let first_payload = payloads.partition_point(|(rel, _)| rel.as_str() < prefix.as_str());
            let payload_below = payloads
                .get(first_payload)
                .is_some_and(|(rel, _)| rel.starts_with(prefix.as_str()));
            let member_below = member_paths
                .range(prefix.clone()..)
                .next()
                .is_some_and(|rel| rel.starts_with(prefix.as_str()));
            !payload_below && !member_below
        })
        .cloned()
        .collect();
    let databases: Vec<DatabaseEntry> = bundles
        .iter()
        .map(|(rel, members, hashes)| {
            // The bundle digest is the hash of the member
            // bytes in bundle order, fed to one hasher member
            // by member: the joined copy this replaces was a
            // further copy of the bundle's bytes held only to
            // be hashed once (WS-A4).
            let mut hasher = Sha256::new();
            for (_, data) in members {
                hasher.update(data);
            }
            DatabaseEntry {
                path: rel.clone(),
                bundle_sha256: hex_lowercase(&hasher.finalize()),
                members: members
                    .iter()
                    .zip(hashes.iter())
                    .map(|((member_rel, data), hash)| DatabaseMember {
                        path: member_rel.clone(),
                        sha256: hash.clone(),
                        size: data.len() as i128,
                        executable: false,
                    })
                    .collect(),
            }
        })
        .collect();
    let manifest = new_manifest(
        session,
        sequence,
        &env_map,
        &payloads,
        databases,
        recorded_directories,
        memory,
        None,
    );
    for (_, members, _) in bundles {
        for (member_rel, data) in members {
            payloads.push((member_rel, data));
        }
    }
    payloads.sort_by(|a, b| a.0.cmp(&b.0));
    publish(store, session, sequence, &manifest, &payloads, memory)?;
    // The mark advances as the publication completes, under
    // the lock this call still holds (WS-39).
    advance_mark(store, session, sequence)?;
    Ok(manifest)
}

/// Wrap one blob store io failure in the write failure
/// message of the store, the shape publish wraps its own
/// assembly failures in.
fn blob_write_error(store: &Path, exc: io::Error) -> Error {
    Error::wayside(format!(
        "the checkpoint cannot be written in the store at {}, {exc}",
        store.display()
    ))
}

/// Store one in-memory byte string as a blob (WS-29): the
/// fork ingest of a /1 or /2 checkpoint's payloads, whose
/// bytes the verified reader has already checked against
/// their record, so the address the stream computes is the
/// recorded one.
fn store_blob_bytes(store: &Path, bytes: &[u8]) -> Result<()> {
    let mut writer = BlobWriter::new(store).map_err(|exc| blob_write_error(store, exc))?;
    writer
        .write_chunk(bytes)
        .map_err(|exc| blob_write_error(store, exc))?;
    writer
        .finish(store)
        .map_err(|exc| blob_write_error(store, exc))?;
    Ok(())
}

/// Capture one declared bundle under /3 (WS-30): Pass 1
/// stream-hashes every standing member, the copy streams
/// each member into its blob staging between the passes
/// through the reader seam, and Pass 2 stream-hashes every
/// member again, each reading judged exactly as
/// read_bundle_pass judges its whole-buffer readings, with
/// the bundle bound judged on the probed sizes and on the
/// streamed counts as they pass it. The member writers are
/// returned unfinished, so a refusal anywhere in the bundle
/// leaves no blob standing for its bytes, and the bundle
/// hasher the copy fed is returned beside them.
fn capture_bundle_v3(
    store: &Path,
    state_dir: &Path,
    declared_rel: &str,
    reader: &StateTreeReader,
) -> Result<(Vec<(String, BlobWriter)>, Sha256)> {
    let names = bundle_names(declared_rel);
    let mut first: Vec<(String, String, u64)> = Vec::new();
    let mut total: u128 = 0;
    for (index, member_rel) in names.iter().enumerate() {
        let member_path = join_rel(state_dir, member_rel);
        match reader.member_len(&member_path) {
            Ok(Some(len)) => {
                if total + len as u128 > BUNDLE_BOUND as u128 {
                    return Err(bound_error(declared_rel));
                }
            }
            Ok(None) => {
                if index == 0 {
                    return Err(changed_during_capture(declared_rel));
                }
                continue;
            }
            Err(_) => return Err(changed_during_capture(declared_rel)),
        }
        let mut pass_hasher = Sha256::new();
        let size = reader
            .read_chunks(&member_path, &mut |chunk: &[u8]| -> io::Result<()> {
                pass_hasher.update(chunk);
                Ok(())
            })
            .map_err(|_| changed_during_capture(declared_rel))?;
        let sha = hex_lowercase(&pass_hasher.finalize());
        total += size as u128;
        if total > BUNDLE_BOUND as u128 {
            return Err(bound_error(declared_rel));
        }
        first.push((member_rel.clone(), sha, size));
    }
    let mut bundle_hasher = Sha256::new();
    let mut writers: Vec<(String, BlobWriter)> = Vec::new();
    for (member_rel, first_sha, first_size) in &first {
        let member_path = join_rel(state_dir, member_rel);
        let mut writer = BlobWriter::new(store).map_err(|exc| blob_write_error(store, exc))?;
        let write_failed = std::cell::Cell::new(false);
        let mut copied: u64 = 0;
        let stream_result = reader.read_chunks(&member_path, &mut |chunk| {
            copied += chunk.len() as u64;
            if copied > *first_size {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "the member grew during its copy",
                ));
            }
            bundle_hasher.update(chunk);
            writer
                .write_chunk(chunk)
                .inspect_err(|_| write_failed.set(true))
        });
        match stream_result {
            Ok(_) => {}
            Err(exc) if write_failed.get() => return Err(blob_write_error(store, exc)),
            Err(_) => return Err(changed_during_capture(declared_rel)),
        }
        let (copy_sha, copy_size) = writer.digest();
        if copy_sha != *first_sha || copy_size != *first_size {
            return Err(changed_during_capture(declared_rel));
        }
        writers.push((member_rel.clone(), writer));
    }
    // Pass 2: the standing set and its sizes must stand
    // exactly as Pass 1 found them, a sidecar appearing or
    // vanishing between the passes refusing the bundle as a
    // change during capture, as the member list comparison
    // of readings_agree refuses it on the standing path.
    let mut second_shape: Vec<(String, u64)> = Vec::new();
    for member_rel in &names {
        let member_path = join_rel(state_dir, member_rel);
        match reader.member_len(&member_path) {
            Ok(Some(len)) => second_shape.push((member_rel.clone(), len)),
            Ok(None) => {}
            Err(_) => return Err(changed_during_capture(declared_rel)),
        }
    }
    let first_shape: Vec<(String, u64)> = first
        .iter()
        .map(|(rel, _, size)| (rel.clone(), *size))
        .collect();
    if second_shape != first_shape {
        return Err(changed_during_capture(declared_rel));
    }
    for (member_rel, first_sha, first_size) in &first {
        let member_path = join_rel(state_dir, member_rel);
        let mut pass_hasher = Sha256::new();
        let size = reader
            .read_chunks(&member_path, &mut |chunk: &[u8]| -> io::Result<()> {
                pass_hasher.update(chunk);
                Ok(())
            })
            .map_err(|_| changed_during_capture(declared_rel))?;
        let sha = hex_lowercase(&pass_hasher.finalize());
        if sha != *first_sha || size != *first_size {
            return Err(changed_during_capture(declared_rel));
        }
    }
    Ok((writers, bundle_hasher))
}

/// Write one checkpoint as wayside-checkpoint/3 (WS-29 to
/// WS-34), under the store lock with its sequence already
/// assigned by checkpoint_inner: stream every regular file
/// into its blob, capture every declared bundle under the
/// bracket of capture_bundle_v3, store the memory document
/// as a blob, and publish the manifest alone. The walked
/// list carries no bytes on this path, so the recorded hash
/// and size of every payload are the copy stream's own, and
/// a regular file whose streamed size differs from the size
/// the walk probed refuses the checkpoint as a change
/// during capture.
#[allow(clippy::too_many_arguments)]
fn write_checkpoint_v3(
    store: &Path,
    session: &str,
    state_dir: &Path,
    reader: &StateTreeReader,
    env_map: &BTreeMap<String, String>,
    memory: &[u8],
    walked: &[WalkedFile],
    declared: &[String],
    member_paths: &BTreeSet<String>,
    shm_paths: &BTreeSet<String>,
    walked_directories: &[String],
    sequence: i64,
    options: &CheckpointOptions,
) -> Result<Manifest> {
    let executable_of = |rel: &str| {
        walked
            .iter()
            .find(|file| file.path == rel)
            .map(|file| file.executable)
            .unwrap_or(false)
    };
    let mut file_entries: Vec<FileEntry> = Vec::new();
    for file in walked {
        if member_paths.contains(&file.path) || shm_paths.contains(&file.path) {
            continue;
        }
        let source = join_rel(state_dir, &file.path);
        let mut input = fs::File::open(&source).map_err(|exc| {
            Error::wayside(format!(
                "the state file at {} cannot be read, {exc}",
                source.display()
            ))
        })?;
        let mut writer = BlobWriter::new(store).map_err(|exc| blob_write_error(store, exc))?;
        let mut buffer = [0u8; STREAM_CHUNK];
        loop {
            let read = input
                .read(&mut buffer)
                .map_err(|exc| blob_write_error(store, exc))?;
            if read == 0 {
                break;
            }
            writer
                .write_chunk(&buffer[..read])
                .map_err(|exc| blob_write_error(store, exc))?;
        }
        let (sha, count, _) = writer
            .finish(store)
            .map_err(|exc| blob_write_error(store, exc))?;
        if count != file.size {
            return Err(Error::wayside(format!(
                "the state file at {} changed size during capture, \
                 so the checkpoint is refused",
                source.display()
            )));
        }
        file_entries.push(FileEntry {
            path: file.path.clone(),
            sha256: sha,
            size: count as i128,
            executable: file.executable,
        });
    }
    let mut databases: Vec<DatabaseEntry> = Vec::new();
    for rel in declared {
        let (writers, bundle_hasher) = capture_bundle_v3(store, state_dir, rel, reader)?;
        let mut members: Vec<DatabaseMember> = Vec::new();
        for (member_rel, writer) in writers {
            let (sha, count, _) = writer
                .finish(store)
                .map_err(|exc| blob_write_error(store, exc))?;
            members.push(DatabaseMember {
                path: member_rel.clone(),
                sha256: sha,
                size: count as i128,
                executable: executable_of(&member_rel),
            });
        }
        databases.push(DatabaseEntry {
            path: rel.clone(),
            bundle_sha256: hex_lowercase(&bundle_hasher.finalize()),
            members,
        });
    }
    let mut memory_writer = BlobWriter::new(store).map_err(|exc| blob_write_error(store, exc))?;
    memory_writer
        .write_chunk(memory)
        .map_err(|exc| blob_write_error(store, exc))?;
    let (memory_sha, memory_count, _) = memory_writer
        .finish(store)
        .map_err(|exc| blob_write_error(store, exc))?;
    // The recorded directories of WS-20, judged on the v3
    // payload set exactly as the standing write judges them
    // on its own: a walked directory is recorded exactly
    // when no recorded payload stands at or below it.
    let payload_paths: Vec<&str> = walked
        .iter()
        .filter(|file| !member_paths.contains(&file.path) && !shm_paths.contains(&file.path))
        .map(|file| file.path.as_str())
        .collect();
    let recorded_directories: Vec<String> = walked_directories
        .iter()
        .filter(|directory| {
            let prefix = format!("{directory}/");
            let first_payload = payload_paths.partition_point(|rel| *rel < prefix.as_str());
            let payload_below = payload_paths
                .get(first_payload)
                .is_some_and(|rel| rel.starts_with(prefix.as_str()));
            let member_below = member_paths
                .range(prefix.clone()..)
                .next()
                .is_some_and(|rel| rel.starts_with(prefix.as_str()));
            !payload_below && !member_below
        })
        .cloned()
        .collect();
    let manifest = new_manifest_v3(
        session,
        sequence,
        env_map,
        file_entries,
        databases,
        recorded_directories,
        MemoryEntry {
            sha256: memory_sha,
            size: memory_count as i128,
        },
        options.lease_epoch,
        options.note.clone(),
        None,
    );
    publish_v3(store, session, sequence, &manifest)?;
    Ok(manifest)
}

fn env_text(env: &BTreeMap<String, String>) -> String {
    let mut text = String::new();
    text.push_str(ENV_HEADER);
    text.push('\n');
    for (key, value) in env {
        text.push_str(&format!("{key}={value}\n"));
    }
    text
}

fn manifest_paths(manifest: &Manifest) -> impl Iterator<Item = &str> {
    manifest
        .files
        .iter()
        .map(|entry| entry.path.as_str())
        .chain(
            manifest
                .databases
                .iter()
                .flat_map(|database| database.members.iter().map(|member| member.path.as_str())),
        )
        .chain(manifest.directories.iter().map(String::as_str))
}

pub(crate) fn find_case_collision(manifest: &Manifest) -> Option<(String, String)> {
    let mut seen: BTreeMap<(String, String), (String, String)> = BTreeMap::new();
    for rel in manifest_paths(manifest) {
        let mut folded_parent = String::new();
        for part in rel.split('/') {
            let folded_part = part.to_lowercase();
            let key = (folded_parent.clone(), folded_part.clone());
            match seen.get(&key) {
                Some((prev_part, prev_rel)) if prev_part != part => {
                    return Some((prev_rel.clone(), rel.to_string()));
                }
                Some(_) => {}
                None => {
                    seen.insert(key, (part.to_string(), rel.to_string()));
                }
            }
            if !folded_parent.is_empty() {
                folded_parent.push('/');
            }
            folded_parent.push_str(&folded_part);
        }
    }
    None
}

fn probe_target_dir(target: &Path) -> io::Result<PathBuf> {
    if target.is_dir() {
        return Ok(target.to_path_buf());
    }
    let mut cursor = target.parent();
    while let Some(ancestor) = cursor {
        if ancestor.as_os_str().is_empty() {
            let cwd = Path::new(".");
            if cwd.is_dir() {
                return Ok(cwd.to_path_buf());
            }
            break;
        }
        if ancestor.is_dir() {
            return Ok(ancestor.to_path_buf());
        }
        cursor = ancestor.parent();
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "no existing ancestor directory stands for the restore target",
    ))
}

fn dir_is_case_insensitive(dir: &Path) -> io::Result<bool> {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStrExt;
        if let Ok(c_path) = std::ffi::CString::new(dir.as_os_str().as_bytes()) {
            let res = unsafe { libc::pathconf(c_path.as_ptr(), libc::_PC_CASE_SENSITIVE) };
            if res == 0 {
                return Ok(true);
            }
            if res >= 1 {
                return Ok(false);
            }
        }
    }
    let token = temporary_hex();
    let lower = dir.join(format!(".wayside-case-{token}-a"));
    let upper = dir.join(format!(".wayside-case-{token}-A"));
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&lower)?;
    drop(file);
    let insensitive = fs::symlink_metadata(&upper).is_ok();
    fs::remove_file(&lower)?;
    Ok(insensitive)
}

fn target_is_case_insensitive(target: &Path) -> io::Result<bool> {
    let dir = probe_target_dir(target)?;
    dir_is_case_insensitive(&dir)
}

fn place(
    target: &Path,
    manifest: &Manifest,
    entries: &[(String, Vec<u8>)],
    memory: &[u8],
    options: &RestoreOptions,
) -> Result<()> {
    // A linked target root refuses on both paths from WS-S2
    // forward (WS-28): a restore through the link would write
    // into a tree the caller did not name.
    if path_is_link_or_reparse(target) {
        return Err(Error::Target(format!(
            "the restore target at {} is a symbolic link, \
             and restore never writes through a link at the target root",
            target.display()
        )));
    }
    if target.exists() && !target.is_dir() {
        return Err(Error::Target(format!(
            "the restore target at {} exists and is not a directory",
            target.display()
        )));
    }
    if target.is_dir() {
        match fs::read_dir(target) {
            Ok(mut read) => {
                if read.next().is_some() {
                    return Err(Error::Target(format!(
                        "the restore target at {} is not empty, \
                         and restore never overwrites a non empty directory",
                        target.display()
                    )));
                }
            }
            Err(exc) => {
                return Err(Error::Target(format!(
                    "the restore target at {} cannot be listed, \
                     and restore never writes into a directory it \
                     cannot show is empty, {exc}",
                    target.display()
                )));
            }
        }
    }
    #[cfg(windows)]
    for rel in manifest_paths(manifest) {
        if crate::manifest::path_has_windows_hazard(rel) {
            return Err(Error::Target(format!(
                "the restore target at {} cannot hold the recorded path {} on Windows",
                target.display(),
                py_repr(rel)
            )));
        }
    }
    if let Some((first, second)) = find_case_collision(manifest) {
        let insensitive = target_is_case_insensitive(target).map_err(|exc| {
            Error::wayside(format!(
                "the restore target at {} cannot be written, {exc}",
                target.display()
            ))
        })?;
        if insensitive {
            return Err(Error::Target(format!(
                "the restore target at {} is on a case insensitive filesystem \
                 and cannot hold both {} and {}",
                target.display(),
                py_repr(&first),
                py_repr(&second)
            )));
        }
    }
    let placed = (|| -> io::Result<()> {
        fs::create_dir_all(target)?;
        write_entries(target, entries)?;
        if options.memory_out.is_none() {
            fs::write(target.join(MEMORY_FILE_NAME), memory)?;
        }
        if options.env_out.is_none() {
            fs::write(target.join(ENV_FILE_NAME), env_text(&manifest.env))?;
        }
        for directory in &manifest.directories {
            fs::create_dir_all(join_rel(target, directory))?;
        }
        Ok(())
    })();
    placed.map_err(|exc| {
        Error::wayside(format!(
            "the restore target at {} cannot be written, {exc}",
            target.display()
        ))
    })?;
    // The out files of WS-26 are written only after the tree
    // stands placed, so a failed restore leaves no out file
    // behind claiming a state the target does not hold.
    write_out_files(options, manifest, memory)
}

/// Write the env text and the memory bytes to the out paths
/// the caller named, each in place of the generated file the
/// restored tree would otherwise carry (WS-26).
fn write_out_files(options: &RestoreOptions, manifest: &Manifest, memory: &[u8]) -> Result<()> {
    if let Some(out) = &options.env_out {
        fs::write(out, env_text(&manifest.env)).map_err(|exc| {
            Error::wayside(format!(
                "the env output file at {} cannot be written, {exc}",
                out.display()
            ))
        })?;
    }
    if let Some(out) = &options.memory_out {
        fs::write(out, memory).map_err(|exc| {
            Error::wayside(format!(
                "the memory output file at {} cannot be written, {exc}",
                out.display()
            ))
        })?;
    }
    Ok(())
}

/// Materialize verified blob entries under a root (WS-31):
/// each entry's parent directories are created and its blob
/// is cloned or copied into place and normalized, in
/// manifest order.
fn materialize_entries(root: &Path, entries: &[(String, PathBuf, bool)]) -> io::Result<()> {
    let mut created_dirs: BTreeSet<PathBuf> = BTreeSet::new();
    for (rel, blob, executable) in entries {
        let dest = join_rel(root, rel);
        if let Some(parent) = dest.parent() {
            if created_dirs.insert(parent.to_path_buf()) {
                fs::create_dir_all(parent)?;
            }
        }
        materialize_blob(blob, &dest, *executable)?;
    }
    Ok(())
}

/// Materialize one wayside-checkpoint/3 checkpoint into a
/// target directory (WS-31): the target checks of place,
/// then every entry materialized from its verified blob,
/// the memory document written from its blob as a plain
/// write, and the env file written exactly as place writes
/// it, the two generated files being writes and not
/// materializations (WS-31).
fn place_v3(
    target: &Path,
    manifest: &Manifest,
    entries: &[(String, PathBuf, bool)],
    memory_blob: &Path,
    options: &RestoreOptions,
) -> Result<()> {
    if path_is_link_or_reparse(target) {
        return Err(Error::Target(format!(
            "the restore target at {} is a symbolic link, \
             and restore never writes through a link at the target root",
            target.display()
        )));
    }
    if target.exists() && !target.is_dir() {
        return Err(Error::Target(format!(
            "the restore target at {} exists and is not a directory",
            target.display()
        )));
    }
    if target.is_dir() {
        match fs::read_dir(target) {
            Ok(mut read) => {
                if read.next().is_some() {
                    return Err(Error::Target(format!(
                        "the restore target at {} is not empty, \
                         and restore never overwrites a non empty directory",
                        target.display()
                    )));
                }
            }
            Err(exc) => {
                return Err(Error::Target(format!(
                    "the restore target at {} cannot be listed, \
                     and restore never writes into a directory it \
                     cannot show is empty, {exc}",
                    target.display()
                )));
            }
        }
    }
    #[cfg(windows)]
    for rel in manifest_paths(manifest) {
        if crate::manifest::path_has_windows_hazard(rel) {
            return Err(Error::Target(format!(
                "the restore target at {} cannot hold the recorded path {} on Windows",
                target.display(),
                py_repr(rel)
            )));
        }
    }
    if let Some((first, second)) = find_case_collision(manifest) {
        let insensitive = target_is_case_insensitive(target).map_err(|exc| {
            Error::wayside(format!(
                "the restore target at {} cannot be written, {exc}",
                target.display()
            ))
        })?;
        if insensitive {
            return Err(Error::Target(format!(
                "the restore target at {} is on a case insensitive filesystem \
                 and cannot hold both {} and {}",
                target.display(),
                py_repr(&first),
                py_repr(&second)
            )));
        }
    }
    let placed = (|| -> io::Result<()> {
        fs::create_dir_all(target)?;
        materialize_entries(target, entries)?;
        if options.memory_out.is_none() {
            copy_file_plain(memory_blob, &target.join(MEMORY_FILE_NAME))?;
        }
        if options.env_out.is_none() {
            fs::write(target.join(ENV_FILE_NAME), env_text(&manifest.env))?;
        }
        for directory in &manifest.directories {
            fs::create_dir_all(join_rel(target, directory))?;
        }
        Ok(())
    })();
    placed.map_err(|exc| {
        Error::wayside(format!(
            "the restore target at {} cannot be written, {exc}",
            target.display()
        ))
    })?;
    // The out files are written only after the tree stands
    // placed, as place writes them (WS-26).
    write_out_files_v3(options, manifest, memory_blob)
}

/// Write the env text and the memory blob to the out paths
/// the caller named, for a /3 restore (WS-26, WS-31): the
/// env text as a plain write, and the memory document
/// streamed plainly from its blob, neither normalized, the
/// generated files being writes and not materializations.
fn write_out_files_v3(
    options: &RestoreOptions,
    manifest: &Manifest,
    memory_blob: &Path,
) -> Result<()> {
    if let Some(out) = &options.env_out {
        fs::write(out, env_text(&manifest.env)).map_err(|exc| {
            Error::wayside(format!(
                "the env output file at {} cannot be written, {exc}",
                out.display()
            ))
        })?;
    }
    if let Some(out) = &options.memory_out {
        copy_file_plain(memory_blob, out).map_err(|exc| {
            Error::wayside(format!(
                "the memory output file at {} cannot be written, {exc}",
                out.display()
            ))
        })?;
    }
    Ok(())
}

/// The restore options of WS-26 and WS-27: the overwrite
/// flag and its preserved paths, and the two out paths that
/// take the generated files out of the restored tree. The
/// default carries no flag and no out path, which is the
/// standing restore exactly.
#[derive(Clone, Default)]
pub struct RestoreOptions {
    /// Whether a populated target directory may be written
    /// under the two phase protocol of WS-27.
    pub overwrite: bool,
    /// The paths an overwrite never touches, each a relative
    /// path under the recorded path rules of WS-5 covering
    /// the entry at the path and everything below it.
    pub preserve: Vec<String>,
    /// Where the recorded env pairs are written instead of
    /// into the restored tree, when named.
    pub env_out: Option<PathBuf>,
    /// Where the memory document is written instead of into
    /// the restored tree, when named.
    pub memory_out: Option<PathBuf>,
}

/// Check one preserved path against the recorded path rules
/// of WS-5, at argument validation before any staging
/// (WS-27): a path outside those rules could name something
/// outside the target, and the exchange never puts its hands
/// outside the tree it was given.
fn validate_preserve_path(rel: &str) -> Result<()> {
    if path_is_unsafe(rel) {
        return Err(Error::wayside(format!(
            "the preserved path {} is not a safe relative path inside the target",
            py_repr(rel)
        )));
    }
    Ok(())
}

/// The absolute form of a path with its dot and dot dot
/// components folded lexically, the form the out path checks
/// compare after the standing prefix is canonicalized.
fn lexical_absolute(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    let mut folded = PathBuf::new();
    for component in absolute.components() {
        match component {
            std::path::Component::ParentDir => {
                folded.pop();
            }
            std::path::Component::CurDir => {}
            other => folded.push(other.as_os_str()),
        }
    }
    folded
}

/// Resolve a path for containment checks: canonicalize the
/// longest standing prefix, so links standing in the parents
/// are followed, and fold the rest lexically onto it. A
/// target that does not stand yet resolves through its
/// standing ancestors, and a spelling test never decides.
fn resolved(path: &Path) -> PathBuf {
    let folded = lexical_absolute(path);
    let mut prefix = folded.clone();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    while !prefix.as_os_str().is_empty() {
        if let Ok(mut canon) = fs::canonicalize(&prefix) {
            for part in tail.iter().rev() {
                canon.push(part);
            }
            return canon;
        }
        match prefix.file_name() {
            Some(name) => {
                tail.push(name.to_os_string());
                prefix = prefix
                    .parent()
                    .map(|parent| parent.to_path_buf())
                    .unwrap_or_default();
            }
            None => break,
        }
    }
    folded
}

/// Whether the resolved path stands strictly inside the
/// resolved root.
fn stands_inside(path: &Path, root: &Path) -> bool {
    path != root && path.starts_with(root)
}

/// Check the out paths of a restore against the target and
/// the store before anything is staged or placed (WS-26):
/// each out path is refused when it is a directory, when it
/// is a symbolic link, when its parent does not stand, when
/// it resolves inside the target or is the target itself,
/// when it stands inside the store, and when the two out
/// paths name one file.
fn validate_out_paths(store: &Path, target: &Path, options: &RestoreOptions) -> Result<()> {
    let target_resolved = resolved(target);
    let store_resolved = resolved(store);
    if let (Some(env_out), Some(memory_out)) = (&options.env_out, &options.memory_out) {
        if resolved(env_out) == resolved(memory_out) {
            return Err(Error::Target(format!(
                "the output paths at {} name one file for both the env pairs \
                 and the memory document, so restore cannot write both there",
                env_out.display()
            )));
        }
    }
    for out in [&options.env_out, &options.memory_out]
        .into_iter()
        .flatten()
    {
        if path_is_link_or_reparse(out) {
            return Err(Error::Target(format!(
                "the output path at {} is a symbolic link, \
                 so restore cannot write through it",
                out.display()
            )));
        }
        if out.is_dir() {
            return Err(Error::Target(format!(
                "the output path at {} is a directory, \
                 so restore cannot write a file there",
                out.display()
            )));
        }
        if let Some(parent) = out.parent() {
            if !parent.as_os_str().is_empty() && !parent.is_dir() {
                return Err(Error::Target(format!(
                    "the output path at {} has no standing parent directory, \
                     so restore cannot write there",
                    out.display()
                )));
            }
        }
        let out_resolved = resolved(out);
        if out_resolved == target_resolved {
            return Err(Error::Target(format!(
                "the output path at {} is the restore target itself, \
                 so restore cannot write a file there",
                out.display()
            )));
        }
        if stands_inside(&out_resolved, &target_resolved) {
            return Err(Error::Target(format!(
                "the output path at {} stands inside the restore target at {}, \
                 so restore cannot write it there",
                out.display(),
                target.display()
            )));
        }
        if out_resolved == store_resolved || stands_inside(&out_resolved, &store_resolved) {
            return Err(Error::Target(format!(
                "the output path at {} stands inside the store at {}, \
                 so restore cannot write it there",
                out.display(),
                store.display()
            )));
        }
    }
    Ok(())
}

/// The names of the entries standing directly in a directory.
fn top_level_names(dir: &Path) -> Result<Vec<String>> {
    let mut names = Vec::new();
    let read = fs::read_dir(dir).map_err(|exc| {
        Error::wayside(format!(
            "the directory at {} cannot be listed, {exc}",
            dir.display()
        ))
    })?;
    for entry in read {
        let entry = entry.map_err(|exc| {
            Error::wayside(format!(
                "the directory at {} cannot be listed, {exc}",
                dir.display()
            ))
        })?;
        names.push(entry.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}

/// Remove one entry, a directory with everything below it or
/// any other entry as a single name.
fn remove_entry(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path).map_err(|exc| {
        Error::wayside(format!(
            "the entry at {} cannot be inspected, {exc}",
            path.display()
        ))
    })?;
    let removed = if meta.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    removed.map_err(|exc| {
        Error::wayside(format!(
            "the entry at {} cannot be removed, {exc}",
            path.display()
        ))
    })
}

/// Exchange one standing target entry with its staged
/// replacement: the kernel-atomic swap where the platform
/// offers it, and the backup rollback where it does not
/// (WS-27).
fn exchange_one(staged_entry: &Path, target_entry: &Path) -> Result<()> {
    match exchange_entries(staged_entry, target_entry) {
        Ok(true) => Ok(()),
        Ok(false) => rollback_exchange(staged_entry, target_entry),
        Err(exc) => Err(Error::wayside(format!(
            "the entry at {} cannot be exchanged with its staged replacement, {exc}",
            target_entry.display()
        ))),
    }
}

/// The backup rollback of one entry: rename the target entry
/// to a backup sibling beside it, rename the staged entry
/// into the target, and remove the backup only when the
/// staged entry stands in place. When the second rename
/// fails the backup is renamed back before the failure is
/// reported, so the target holds the whole old entry or the
/// whole new entry and never neither, and a backup that
/// cannot be restored is named in the failure message.
fn rollback_exchange(staged_entry: &Path, target_entry: &Path) -> Result<()> {
    let parent = target_entry.parent().unwrap_or_else(|| Path::new("."));
    let mut backup: Option<PathBuf> = None;
    for _ in 0..16 {
        let candidate = parent.join(format!(".wayside-backup-{}", temporary_hex()));
        if fs::symlink_metadata(&candidate).is_err() {
            backup = Some(candidate);
            break;
        }
    }
    let Some(backup) = backup else {
        return Err(Error::wayside(format!(
            "no backup name stands free beside the entry at {}",
            target_entry.display()
        )));
    };
    fs::rename(target_entry, &backup).map_err(|exc| {
        Error::wayside(format!(
            "the entry at {} cannot be moved aside for its replacement, {exc}",
            target_entry.display()
        ))
    })?;
    match fs::rename(staged_entry, target_entry) {
        Ok(()) => remove_entry(&backup),
        Err(exc) => match fs::rename(&backup, target_entry) {
            Ok(()) => Err(Error::wayside(format!(
                "the staged entry for {} cannot be placed, {exc}, \
                 and the standing entry was restored from its backup",
                target_entry.display()
            ))),
            Err(_) => Err(Error::wayside(format!(
                "the staged entry for {} cannot be placed, {exc}, \
                 and the standing entry could not be restored \
                 and stands at {}",
                target_entry.display(),
                backup.display()
            ))),
        },
    }
}

/// The exchange pass of the overwrite protocol, working one
/// directory level at a time so a preserved path below the
/// top level is honoured by descent rather than by a whole
/// subtree swap. The pass only exchanges and places: the
/// entries the staging lacks are collected as it goes and
/// removed by the caller after every exchange has succeeded,
/// which is the order WS-27 states.
struct Exchange<'a> {
    preserve: &'a [String],
    removals: Vec<PathBuf>,
    prunes: Vec<PathBuf>,
}

impl Exchange<'_> {
    /// Whether a preserved path covers the entry at this
    /// relative path, the entry itself or an ancestor of it
    /// being named.
    fn covered(&self, rel: &str) -> bool {
        self.preserve
            .iter()
            .any(|path| rel == path || rel.starts_with(&format!("{path}/")))
    }

    /// Whether any preserved path stands strictly below this
    /// relative path.
    fn preserve_below(&self, rel: &str) -> bool {
        self.preserve
            .iter()
            .any(|path| path.starts_with(&format!("{rel}/")))
    }

    /// Exchange the entries of one level: staged entries the
    /// target lacks are renamed into place and entries
    /// standing on both sides are exchanged, with preserved
    /// paths skipped in both directions and partially
    /// preserved subtrees descended into. Target entries the
    /// staging lacks are collected for the removal pass, not
    /// touched here.
    fn exchange_level(&mut self, staged_dir: &Path, target_dir: &Path, prefix: &str) -> Result<()> {
        let staged_names = if staged_dir.is_dir() {
            top_level_names(staged_dir)?
        } else {
            Vec::new()
        };
        let target_names = if target_dir.is_dir() {
            top_level_names(target_dir)?
        } else {
            Vec::new()
        };
        let join = |name: &str| {
            if prefix.is_empty() {
                name.to_string()
            } else {
                format!("{prefix}/{name}")
            }
        };
        for name in &staged_names {
            let rel = join(name);
            if self.covered(&rel) {
                continue;
            }
            let staged_entry = staged_dir.join(name);
            let target_entry = target_dir.join(name);
            let target_stands = fs::symlink_metadata(&target_entry).is_ok();
            if self.preserve_below(&rel) {
                // A preserved path stands below this entry, so
                // the entry is exchanged by descent, and both
                // sides must be directories for the descent to
                // honour what stands below.
                let staged_is_dir = staged_entry.is_dir();
                let target_is_dir =
                    !target_stands || fs::symlink_metadata(&target_entry).is_ok_and(|m| m.is_dir());
                if !staged_is_dir || !target_is_dir {
                    return Err(Error::Target(format!(
                        "a preserved path stands below {}, which the checkpoint \
                         does not record as a directory standing over a directory, \
                         so the overwrite cannot keep it",
                        py_repr(&rel)
                    )));
                }
                if !target_stands {
                    fs::create_dir(&target_entry).map_err(|exc| {
                        Error::wayside(format!(
                            "the restore target at {} cannot be written, {exc}",
                            target_entry.display()
                        ))
                    })?;
                }
                self.exchange_level(&staged_entry, &target_entry, &rel)?;
            } else if target_stands {
                exchange_one(&staged_entry, &target_entry)?;
            } else {
                fs::rename(&staged_entry, &target_entry).map_err(|exc| {
                    Error::wayside(format!(
                        "the staged entry for {} cannot be placed, {exc}",
                        target_entry.display()
                    ))
                })?;
            }
        }
        self.collect_removals(&staged_names, &target_names, target_dir, prefix)
    }

    /// Collect the target entries of one level that the
    /// staging lacks, for the removal pass that runs after
    /// every exchange has succeeded. A target entry with a
    /// preserved path below it is descended into rather than
    /// collected whole, and the directory itself is pruned
    /// afterwards if the removals leave it empty.
    fn collect_removals(
        &mut self,
        staged_names: &[String],
        target_names: &[String],
        target_dir: &Path,
        prefix: &str,
    ) -> Result<()> {
        let join = |name: &str| {
            if prefix.is_empty() {
                name.to_string()
            } else {
                format!("{prefix}/{name}")
            }
        };
        let mut insensitive: Option<bool> = None;
        for name in target_names {
            let rel = join(name);
            if self.covered(&rel) || staged_names.contains(name) {
                continue;
            }
            let target_entry = target_dir.join(name);
            if self.preserve_below(&rel) {
                let below_names = if target_entry.is_dir() {
                    top_level_names(&target_entry)?
                } else {
                    Vec::new()
                };
                self.collect_removals(&[], &below_names, &target_entry, &rel)?;
                self.prunes.push(target_entry);
                continue;
            }
            // On a case-insensitive filesystem a target entry
            // whose name differs from a staged name only in
            // case is the same entry the exchange already
            // judged, and it is not removed beside its restored
            // spelling (WS-27).
            if staged_names
                .iter()
                .any(|staged| staged.eq_ignore_ascii_case(name))
            {
                if insensitive.is_none() {
                    insensitive = Some(dir_is_case_insensitive(target_dir).map_err(|exc| {
                        Error::wayside(format!(
                            "the restore target at {} cannot be probed, {exc}",
                            target_dir.display()
                        ))
                    })?);
                }
                if insensitive == Some(true) {
                    continue;
                }
            }
            self.removals.push(target_entry);
        }
        Ok(())
    }

    /// Run the removal pass the exchange collected: every
    /// collected entry goes, and a directory a preserved path
    /// passes through is pruned only when the removals left
    /// it empty, so a directory still holding a preserved
    /// entry stands.
    fn remove_collected(self) -> Result<()> {
        for entry in &self.removals {
            remove_entry(entry)?;
        }
        for dir in &self.prunes {
            if dir.is_dir() && fs::read_dir(dir).is_ok_and(|mut read| read.next().is_none()) {
                fs::remove_dir(dir).map_err(|exc| {
                    Error::wayside(format!(
                        "the entry at {} cannot be removed, {exc}",
                        dir.display()
                    ))
                })?;
            }
        }
        Ok(())
    }
}

/// Re-read one staged payload in the staging directory and
/// check it against its recorded hash and size (WS-27): the
/// second verification of the overwrite protocol, judging the
/// bytes the exchange will place rather than the bytes the
/// store holds.
fn check_staged(staging: &Path, rel: &str, sha256: &str, size: i128) -> Result<()> {
    let path = join_rel(staging, rel);
    let data = fs::read(&path).map_err(|exc| {
        Error::wayside(format!(
            "the staged payload for {rel} cannot be read, {exc}"
        ))
    })?;
    if data.len() as i128 != size || sha256_hex(&data) != sha256 {
        return Err(Error::Corrupt(format!(
            "the staged payload for {rel} does not match its recorded \
             hash and size, so the overwrite is refused and the \
             target stands as it was found"
        )));
    }
    Ok(())
}

/// Write into a populated target directory under the two
/// phase protocol of WS-27: stage the whole restored tree
/// beside the target and verify every staged payload there,
/// then exchange the entries one by one.
fn place_overwrite(
    target: &Path,
    manifest: &Manifest,
    entries: &[(String, Vec<u8>)],
    memory: &[u8],
    options: &RestoreOptions,
) -> Result<()> {
    // A linked target root refuses on both paths (WS-28).
    if path_is_link_or_reparse(target) {
        return Err(Error::Target(format!(
            "the restore target at {} is a symbolic link, \
             and restore never writes through a link at the target root",
            target.display()
        )));
    }
    if target.exists() && !target.is_dir() {
        return Err(Error::Target(format!(
            "the restore target at {} exists and is not a directory",
            target.display()
        )));
    }
    if target.is_dir() {
        fs::read_dir(target).map_err(|exc| {
            Error::Target(format!(
                "the restore target at {} cannot be listed, \
                 and an overwrite never writes into a directory it cannot list, {exc}",
                target.display()
            ))
        })?;
    }
    #[cfg(windows)]
    for rel in manifest_paths(manifest) {
        if crate::manifest::path_has_windows_hazard(rel) {
            return Err(Error::Target(format!(
                "the restore target at {} cannot hold the recorded path {} on Windows",
                target.display(),
                py_repr(rel)
            )));
        }
    }
    if let Some((first, second)) = find_case_collision(manifest) {
        let insensitive = target_is_case_insensitive(target).map_err(|exc| {
            Error::wayside(format!(
                "the restore target at {} cannot be written, {exc}",
                target.display()
            ))
        })?;
        if insensitive {
            return Err(Error::Target(format!(
                "the restore target at {} is on a case insensitive filesystem \
                 and cannot hold both {} and {}",
                target.display(),
                py_repr(&first),
                py_repr(&second)
            )));
        }
    }
    let parent = match target.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        Some(_) => PathBuf::from("."),
        None => {
            return Err(Error::Target(format!(
                "the restore target at {} has no parent directory \
                 to stage an overwrite beside",
                target.display()
            )))
        }
    };
    // The staging directory stands beside the target under a
    // name this run creates, so the exchange and every rename
    // of it stay on the target's filesystem, and a run never
    // removes a sibling it did not create in that run (WS-27).
    fs::create_dir_all(&parent).map_err(|exc| {
        Error::wayside(format!(
            "the overwrite staging directory beside the restore \
             target at {} cannot be created, {exc}",
            target.display()
        ))
    })?;
    let mut staging: Option<PathBuf> = None;
    for _ in 0..16 {
        let candidate = parent.join(format!(".wayside-stage-{}", temporary_hex()));
        match fs::create_dir(&candidate) {
            Ok(()) => {
                staging = Some(candidate);
                break;
            }
            Err(exc) if exc.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(exc) => {
                return Err(Error::wayside(format!(
                    "the overwrite staging directory beside the restore \
                     target at {} cannot be created, {exc}",
                    target.display()
                )))
            }
        }
    }
    let Some(staging) = staging else {
        return Err(Error::wayside(format!(
            "the overwrite staging directory beside the restore \
             target at {} cannot be created, no name stands free",
            target.display()
        )));
    };
    let outcome = overwrite_phases(&staging, target, manifest, entries, memory, options);
    if outcome.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    outcome?;
    // A completed overwrite removes its own staging directory
    // whole, with every entry the exchange swapped out of the
    // target standing in it (WS-27).
    fs::remove_dir_all(&staging).map_err(|exc| {
        Error::wayside(format!(
            "the overwrite staging directory at {} cannot be removed, {exc}",
            staging.display()
        ))
    })?;
    write_out_files(options, manifest, memory)
}

/// The two phases of an overwrite once its staging directory
/// stands: materialize and verify in staging, probe the
/// filesystem, then exchange.
fn overwrite_phases(
    staging: &Path,
    target: &Path,
    manifest: &Manifest,
    entries: &[(String, Vec<u8>)],
    memory: &[u8],
    options: &RestoreOptions,
) -> Result<()> {
    let staged = (|| -> io::Result<()> {
        write_entries(staging, entries)?;
        if options.memory_out.is_none() {
            fs::write(staging.join(MEMORY_FILE_NAME), memory)?;
        }
        if options.env_out.is_none() {
            fs::write(staging.join(ENV_FILE_NAME), env_text(&manifest.env))?;
        }
        for directory in &manifest.directories {
            fs::create_dir_all(join_rel(staging, directory))?;
        }
        Ok(())
    })();
    staged.map_err(|exc| {
        Error::wayside(format!(
            "the overwrite staging directory at {} cannot be written, {exc}",
            staging.display()
        ))
    })?;
    for entry in &manifest.files {
        check_staged(staging, &entry.path, &entry.sha256, entry.size)?;
    }
    for database in &manifest.databases {
        for member in &database.members {
            check_staged(staging, &member.path, &member.sha256, member.size)?;
        }
    }
    // Exchange and rename are same-filesystem operations, so
    // a staging directory standing on another filesystem than
    // the target, which a mount point at the target itself
    // produces, refuses here as a pre-flight failure with the
    // target untouched.
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let staging_dev = fs::metadata(staging).map(|meta| meta.dev());
        let target_dev = fs::metadata(target).map(|meta| meta.dev());
        if let (Ok(staging_dev), Ok(target_dev)) = (staging_dev, target_dev) {
            if staging_dev != target_dev {
                return Err(Error::Target(format!(
                    "the overwrite staging directory at {} stands on a \
                     different filesystem than the restore target at {}, \
                     so its entries cannot be exchanged",
                    staging.display(),
                    target.display()
                )));
            }
        }
    }
    if !target.is_dir() {
        fs::create_dir_all(target).map_err(|exc| {
            Error::wayside(format!(
                "the restore target at {} cannot be written, {exc}",
                target.display()
            ))
        })?;
    }
    let mut exchange = Exchange {
        preserve: &options.preserve,
        removals: Vec::new(),
        prunes: Vec::new(),
    };
    exchange.exchange_level(staging, target, "")?;
    exchange.remove_collected()
}

/// Write a wayside-checkpoint/3 checkpoint into a populated
/// target directory under the two phase protocol of WS-27
/// (WS-31): the target checks and the staging discipline of
/// place_overwrite, with the staging filled by
/// materialization from the verified blobs.
fn place_overwrite_v3(
    target: &Path,
    manifest: &Manifest,
    entries: &[(String, PathBuf, bool)],
    memory_blob: &Path,
    options: &RestoreOptions,
) -> Result<()> {
    // A linked target root refuses on both paths (WS-28).
    if path_is_link_or_reparse(target) {
        return Err(Error::Target(format!(
            "the restore target at {} is a symbolic link, \
             and restore never writes through a link at the target root",
            target.display()
        )));
    }
    if target.exists() && !target.is_dir() {
        return Err(Error::Target(format!(
            "the restore target at {} exists and is not a directory",
            target.display()
        )));
    }
    if target.is_dir() {
        fs::read_dir(target).map_err(|exc| {
            Error::Target(format!(
                "the restore target at {} cannot be listed, \
                 and an overwrite never writes into a directory it cannot list, {exc}",
                target.display()
            ))
        })?;
    }
    #[cfg(windows)]
    for rel in manifest_paths(manifest) {
        if crate::manifest::path_has_windows_hazard(rel) {
            return Err(Error::Target(format!(
                "the restore target at {} cannot hold the recorded path {} on Windows",
                target.display(),
                py_repr(rel)
            )));
        }
    }
    if let Some((first, second)) = find_case_collision(manifest) {
        let insensitive = target_is_case_insensitive(target).map_err(|exc| {
            Error::wayside(format!(
                "the restore target at {} cannot be written, {exc}",
                target.display()
            ))
        })?;
        if insensitive {
            return Err(Error::Target(format!(
                "the restore target at {} is on a case insensitive filesystem \
                 and cannot hold both {} and {}",
                target.display(),
                py_repr(&first),
                py_repr(&second)
            )));
        }
    }
    let parent = match target.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        Some(_) => PathBuf::from("."),
        None => {
            return Err(Error::Target(format!(
                "the restore target at {} has no parent directory \
                 to stage an overwrite beside",
                target.display()
            )))
        }
    };
    // The staging directory stands beside the target under a
    // name this run creates, so the exchange and every rename
    // of it stay on the target's filesystem, and a run never
    // removes a sibling it did not create in that run (WS-27).
    fs::create_dir_all(&parent).map_err(|exc| {
        Error::wayside(format!(
            "the overwrite staging directory beside the restore \
             target at {} cannot be created, {exc}",
            target.display()
        ))
    })?;
    let mut staging: Option<PathBuf> = None;
    for _ in 0..16 {
        let candidate = parent.join(format!(".wayside-stage-{}", temporary_hex()));
        match fs::create_dir(&candidate) {
            Ok(()) => {
                staging = Some(candidate);
                break;
            }
            Err(exc) if exc.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(exc) => {
                return Err(Error::wayside(format!(
                    "the overwrite staging directory beside the restore \
                     target at {} cannot be created, {exc}",
                    target.display()
                )))
            }
        }
    }
    let Some(staging) = staging else {
        return Err(Error::wayside(format!(
            "the overwrite staging directory beside the restore \
             target at {} cannot be created, no name stands free",
            target.display()
        )));
    };
    let outcome = overwrite_phases_v3(&staging, target, manifest, entries, memory_blob, options);
    if outcome.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    outcome?;
    // A completed overwrite removes its own staging directory
    // whole, with every entry the exchange swapped out of the
    // target standing in it (WS-27).
    fs::remove_dir_all(&staging).map_err(|exc| {
        Error::wayside(format!(
            "the overwrite staging directory at {} cannot be removed, {exc}",
            staging.display()
        ))
    })?;
    write_out_files_v3(options, manifest, memory_blob)
}

/// The two phases of a /3 overwrite once its staging
/// directory stands: materialize from the verified blobs
/// and verify in staging, probe the filesystem, then
/// exchange, exactly as overwrite_phases runs them for the
/// standing formats (WS-27, WS-31).
fn overwrite_phases_v3(
    staging: &Path,
    target: &Path,
    manifest: &Manifest,
    entries: &[(String, PathBuf, bool)],
    memory_blob: &Path,
    options: &RestoreOptions,
) -> Result<()> {
    let staged = (|| -> io::Result<()> {
        materialize_entries(staging, entries)?;
        if options.memory_out.is_none() {
            copy_file_plain(memory_blob, &staging.join(MEMORY_FILE_NAME))?;
        }
        if options.env_out.is_none() {
            fs::write(staging.join(ENV_FILE_NAME), env_text(&manifest.env))?;
        }
        for directory in &manifest.directories {
            fs::create_dir_all(join_rel(staging, directory))?;
        }
        Ok(())
    })();
    staged.map_err(|exc| {
        Error::wayside(format!(
            "the overwrite staging directory at {} cannot be written, {exc}",
            staging.display()
        ))
    })?;
    for entry in &manifest.files {
        check_staged(staging, &entry.path, &entry.sha256, entry.size)?;
    }
    for database in &manifest.databases {
        for member in &database.members {
            check_staged(staging, &member.path, &member.sha256, member.size)?;
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let staging_dev = fs::metadata(staging).map(|meta| meta.dev());
        let target_dev = fs::metadata(target).map(|meta| meta.dev());
        if let (Ok(staging_dev), Ok(target_dev)) = (staging_dev, target_dev) {
            if staging_dev != target_dev {
                return Err(Error::Target(format!(
                    "the overwrite staging directory at {} stands on a \
                     different filesystem than the restore target at {}, \
                     so its entries cannot be exchanged",
                    staging.display(),
                    target.display()
                )));
            }
        }
    }
    if !target.is_dir() {
        fs::create_dir_all(target).map_err(|exc| {
            Error::wayside(format!(
                "the restore target at {} cannot be written, {exc}",
                target.display()
            ))
        })?;
    }
    let mut exchange = Exchange {
        preserve: &options.preserve,
        removals: Vec::new(),
        prunes: Vec::new(),
    };
    exchange.exchange_level(staging, target, "")?;
    exchange.remove_collected()
}

/// Materialize one checkpoint into the target directory.
/// Every recorded hash is verified before anything is placed,
/// so a corrupt checkpoint leaves the target exactly as it
/// was found.
pub fn restore(store: &Path, session: &str, sequence: i64, target: &Path) -> Result<Manifest> {
    restore_with_options(store, session, sequence, target, &RestoreOptions::default())
}

/// Materialize one checkpoint under the restore options of
/// WS-26 and WS-27. The standing restore is this call with
/// the default options, and its signatures and behaviour are
/// unchanged for every caller that does not name an option.
pub fn restore_with_options(
    store: &Path,
    session: &str,
    sequence: i64,
    target: &Path,
    options: &RestoreOptions,
) -> Result<Manifest> {
    validate_session_id(session)?;
    validate_sequence(sequence)?;
    for path in &options.preserve {
        validate_preserve_path(path)?;
    }
    validate_out_paths(store, target, options)?;
    let manifest = load_manifest(store, session, sequence)?;
    #[cfg(windows)]
    for rel in manifest_paths(&manifest) {
        if crate::manifest::path_has_windows_hazard(rel) {
            return Err(Error::Target(format!(
                "the restore target at {} cannot hold the recorded path {} on Windows",
                target.display(),
                py_repr(rel)
            )));
        }
    }
    if manifest_is_v3(&manifest) {
        let (entries, memory_blob) = read_verified_paths(store, session, sequence, &manifest)?;
        if options.overwrite {
            place_overwrite_v3(target, &manifest, &entries, &memory_blob, options)?;
        } else {
            place_v3(target, &manifest, &entries, &memory_blob, options)?;
        }
        return Ok(manifest);
    }
    let (entries, memory) = read_verified(store, session, sequence, &manifest)?;
    if options.overwrite {
        place_overwrite(target, &manifest, &entries, &memory, options)?;
    } else {
        place(target, &manifest, &entries, &memory, options)?;
    }
    Ok(manifest)
}

/// Restore a checkpoint that stands earlier than the newest
/// one.
pub fn rewind(store: &Path, session: &str, sequence: i64, target: &Path) -> Result<Manifest> {
    rewind_with_options(store, session, sequence, target, &RestoreOptions::default())
}

/// Restore a checkpoint that stands earlier than the newest
/// one, under the restore options of WS-26 and WS-27, through
/// the one restore path both commands share.
pub fn rewind_with_options(
    store: &Path,
    session: &str,
    sequence: i64,
    target: &Path,
    options: &RestoreOptions,
) -> Result<Manifest> {
    validate_session_id(session)?;
    validate_sequence(sequence)?;
    check_session_links(store, session)?;
    require_session(store, session)?;
    let sequences = published_sequences(store, session);
    if sequences.is_empty() {
        return Err(Error::NotFound(format!(
            "session {session} holds no checkpoints in the store at {}",
            store.display()
        )));
    }
    if sequence == *sequences.last().unwrap() {
        return Err(Error::wayside(format!(
            "checkpoint {sequence} is the newest checkpoint of session \
             {session}, and rewind names an earlier one, so use restore \
             for the newest"
        )));
    }
    if !sequences.contains(&sequence) {
        return Err(no_checkpoint(store, session, sequence));
    }
    restore_with_options(store, session, sequence, target, options)
}

/// Start a new session whose first checkpoint copies a named
/// one. The source checkpoint is verified against its own
/// hashes before anything is copied, and the new manifest
/// records the lineage.
pub fn fork(
    store: &Path,
    source_session: &str,
    sequence: i64,
    new_session: &str,
) -> Result<Manifest> {
    validate_session_id(source_session)?;
    validate_session_id(new_session)?;
    validate_sequence(sequence)?;
    check_session_links(store, new_session)?;
    let manifest = load_manifest(store, source_session, sequence)?;
    let (entries, memory) = read_verified(store, source_session, sequence, &manifest)?;
    let _lock = locked(store)?;
    if !published_sequences(store, new_session).is_empty() {
        return Err(Error::wayside(format!(
            "session {new_session} already holds a checkpoint in \
             the store at {}, so fork will not overwrite it",
            store.display()
        )));
    }
    create_checkpoints_dir(store, new_session)?;
    // Fork assigns through the high-water mark of WS-39, in
    // place of the literal first sequence it wrote before
    // this amendment.
    let assigned = assign_sequence(store, new_session, "the fork")?;
    // Fork follows the standing of the store it writes into
    // (WS-29): where the store stands initialized, or the
    // source is itself a /3 checkpoint, the fork is written
    // as /3, and a /1 or /2 source's payloads enter the blob
    // store under the lock, each already verified against
    // its record by the read above. A /3 source's payloads
    // already stand in the store, deduplication being
    // store-wide, so nothing is copied for one.
    let write_v3 = store_is_v3_initialized(store) || manifest_is_v3(&manifest);
    // The dual lock of WS-37, as at the checkpoint seat: a
    // fork that writes /3 or ingests into the blob store
    // holds the blobs lock in shared mode from before its
    // first blob staging until publication completes.
    let _blobs_lock = if write_v3 {
        Some(locked_blobs(store, true)?)
    } else {
        None
    };
    if write_v3 && !manifest_is_v3(&manifest) {
        for (_, data) in &entries {
            store_blob_bytes(store, data)?;
        }
        store_blob_bytes(store, &memory)?;
    }
    let mut forked = Manifest {
        session: new_session.to_string(),
        sequence: assigned,
        created_at: now_isoformat(),
        forked_from: Some(ForkRef {
            session: source_session.to_string(),
            sequence: sequence as i128,
        }),
        ..manifest
    };
    if write_v3 {
        forked.format = FORMAT_V3.to_string();
        publish_v3(store, new_session, assigned, &forked)?;
    } else {
        publish(store, new_session, assigned, &forked, &entries, &memory)?;
    }
    // The mark advances as the publication completes, under
    // the lock this call still holds (WS-39).
    advance_mark(store, new_session, assigned)?;
    Ok(forked)
}

/// Whether a name is a blob fan-out directory name, exactly
/// two lowercase hex characters (WS-29).
fn is_fanout_name(name: &str) -> bool {
    name.len() == 2
        && name
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Whether a name is the tail of a blob address inside its
/// fan-out directory, exactly sixty-two lowercase hex
/// characters (WS-29).
fn is_blob_tail_name(name: &str) -> bool {
    name.len() == 62
        && name
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Collect the store's unreferenced blobs (WS-38). Takes the
/// store lock and then the blobs lock exclusive, in the order
/// of WS-37, computes the live set from every /3 manifest in
/// the store at its three blob seats, and deletes the finished
/// blobs outside the live set, the staging files standing in
/// blobs, and the fan-out directories left empty. Foreign
/// shapes inside blobs are never deleted and are reported as
/// standing. A store whose blobs do not stand sweeps as a
/// clean no-op creating neither blobs nor the second lock
/// file. A damaged manifest refuses the sweep whole before
/// anything is deleted. A dry run computes the same report
/// and deletes nothing.
pub fn gc(store: &Path, dry_run: bool) -> Result<GcReport> {
    let _lock = locked(store)?;
    let blobs = blobs_dir(store);
    let blobs_meta = match fs::symlink_metadata(&blobs) {
        Ok(meta) => meta,
        Err(_) => {
            return Ok(GcReport {
                examined: 0,
                kept: 0,
                removed: 0,
                staging_removed: 0,
                bytes_reclaimed: 0,
                foreign: Vec::new(),
            });
        }
    };
    if !blobs_meta.is_dir() || blobs_meta.file_type().is_symlink() {
        return Err(Error::Corrupt(format!(
            "the store is corrupt, what stands at {} is not a directory, \
             and the blob store stands as a directory at the store root",
            blobs.display()
        )));
    }
    let _blobs_lock = locked_blobs(store, false)?;
    // The live set, from /3 manifests alone. In a /1 and a /2
    // manifest the hash fields name per-checkpoint copies and
    // never blobs, so the census branches on the format of
    // each manifest it reads (WS-38).
    let mut live: BTreeSet<String> = BTreeSet::new();
    for session in sessions_census(store)? {
        check_session_links(store, &session)?;
        for (sequence, _) in sequence_slots(store, &session) {
            let manifest = load_manifest(store, &session, sequence)?;
            if manifest_is_v3(&manifest) {
                for file in &manifest.files {
                    live.insert(file.sha256.clone());
                }
                for database in &manifest.databases {
                    for member in &database.members {
                        live.insert(member.sha256.clone());
                    }
                }
                live.insert(manifest.memory.sha256.clone());
            }
        }
    }
    let read_err = |exc: io::Error| {
        Error::wayside(format!(
            "the store at {} cannot be read, {exc}",
            store.display()
        ))
    };
    let write_err = |exc: io::Error| {
        Error::wayside(format!(
            "the store at {} cannot be written, {exc}",
            store.display()
        ))
    };
    let mut report = GcReport {
        examined: 0,
        kept: 0,
        removed: 0,
        staging_removed: 0,
        bytes_reclaimed: 0,
        foreign: Vec::new(),
    };
    let mut root_entries: Vec<(String, PathBuf, fs::FileType)> = Vec::new();
    for entry in fs::read_dir(&blobs).map_err(read_err)? {
        let entry = entry.map_err(read_err)?;
        let file_type = entry.file_type().map_err(read_err)?;
        root_entries.push((
            entry.file_name().to_string_lossy().into_owned(),
            entry.path(),
            file_type,
        ));
    }
    root_entries.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, path, file_type) in root_entries {
        if name.starts_with(".tmp-") && file_type.is_file() {
            // A staging file standing while both locks are
            // held is dead by construction, because a live
            // writer stages only while it holds the blobs
            // lock in shared mode (WS-37).
            report.staging_removed += 1;
            report.bytes_reclaimed += fs::symlink_metadata(&path).map_err(read_err)?.len();
            if !dry_run {
                fs::remove_file(&path).map_err(write_err)?;
            }
        } else if is_fanout_name(&name) && file_type.is_dir() {
            let mut children: Vec<(String, PathBuf, fs::FileType)> = Vec::new();
            for entry in fs::read_dir(&path).map_err(read_err)? {
                let entry = entry.map_err(read_err)?;
                let child_type = entry.file_type().map_err(read_err)?;
                children.push((
                    entry.file_name().to_string_lossy().into_owned(),
                    entry.path(),
                    child_type,
                ));
            }
            children.sort_by(|a, b| a.0.cmp(&b.0));
            for (child_name, child_path, child_type) in children {
                if is_blob_tail_name(&child_name) && child_type.is_file() {
                    report.examined += 1;
                    let address = format!("{name}{child_name}");
                    if live.contains(&address) {
                        report.kept += 1;
                    } else {
                        report.removed += 1;
                        report.bytes_reclaimed +=
                            fs::symlink_metadata(&child_path).map_err(read_err)?.len();
                        if !dry_run {
                            fs::remove_file(&child_path).map_err(write_err)?;
                        }
                    }
                } else {
                    report.foreign.push(child_path.display().to_string());
                }
            }
            if !dry_run {
                // The fan-out directory goes when the sweep
                // emptied it or it already stood empty, and
                // stands while anything stands inside it.
                let stands_empty = fs::read_dir(&path).map_err(read_err)?.next().is_none();
                if stands_empty {
                    fs::remove_dir(&path).map_err(write_err)?;
                } else {
                    crate::store::sync_dir(&path).map_err(write_err)?;
                }
            }
        } else {
            report.foreign.push(path.display().to_string());
        }
    }
    if !dry_run {
        crate::store::sync_dir(&blobs).map_err(write_err)?;
    }
    report.foreign.sort();
    Ok(report)
}

/// Which checkpoints a prune deletes (WS-39): exactly the
/// one named sequence, or every counted checkpoint earlier
/// than the newest named count.
#[derive(Debug, Clone, PartialEq)]
pub enum PruneSelection {
    /// Delete exactly the named sequence.
    Sequence(i64),
    /// Delete every counted checkpoint earlier than the newest named count.
    KeepLast(u64),
}

/// Delete counted checkpoints of one session by slot
/// (WS-39). Takes the store lock alone, because prune touches
/// no blob. Selection is by counted slot, so a damaged slot
/// can be selected and deleted without its manifest being
/// read. A selected slot standing as anything other than a
/// directory refuses as corrupt before anything is deleted.
/// The high-water mark is never lowered, and on a session
/// carrying no mark the mark is written at the standing
/// derivation before anything is deleted, so the first prune
/// of a legacy store establishes the record ahead of the
/// deletion.
pub fn prune(store: &Path, session: &str, selection: PruneSelection) -> Result<PruneReport> {
    validate_session_id(session)?;
    if let PruneSelection::Sequence(sequence) = selection {
        validate_sequence(sequence)?;
    }
    let _lock = locked(store)?;
    check_session_links(store, session)?;
    require_session(store, session)?;
    if read_mark(store, session)?.is_none() {
        let derived = derived_sequence(store, session, "the prune")?;
        write_mark(store, session, derived as i128)?;
    }
    let counted = published_sequences(store, session);
    let selected: Vec<i64> = match selection {
        PruneSelection::Sequence(sequence) => {
            if !counted.contains(&sequence) {
                return Err(no_checkpoint(store, session, sequence));
            }
            vec![sequence]
        }
        PruneSelection::KeepLast(keep) => {
            let keep = usize::try_from(keep).unwrap_or(usize::MAX);
            let drop_count = counted.len().saturating_sub(keep);
            counted[..drop_count].to_vec()
        }
    };
    // Every selected slot is judged before anything is
    // deleted, so a refusal leaves the session untouched.
    let slots = sequence_slots(store, session);
    for sequence in &selected {
        let stands_as_directory = slots
            .iter()
            .find(|(slot, _)| slot == sequence)
            .map(|(_, stands)| *stands)
            .unwrap_or(false);
        if !stands_as_directory {
            let path = crate::store::checkpoints_dir(store, session)
                .join(crate::store::sequence_name(*sequence));
            return Err(Error::Corrupt(format!(
                "the store is corrupt, checkpoint {sequence} of session {session} \
                 stands at {} as something other than a directory, so prune \
                 will not remove it",
                path.display()
            )));
        }
    }
    let write_err = |exc: io::Error| {
        Error::wayside(format!(
            "the store at {} cannot be written, {exc}",
            store.display()
        ))
    };
    for sequence in &selected {
        let path = crate::store::checkpoints_dir(store, session)
            .join(crate::store::sequence_name(*sequence));
        fs::remove_dir_all(&path).map_err(write_err)?;
    }
    if !selected.is_empty() {
        crate::store::sync_dir(&crate::store::checkpoints_dir(store, session))
            .map_err(write_err)?;
    }
    Ok(PruneReport {
        session: session.to_string(),
        removed: selected,
    })
}

/// List the sessions of the store (WS-40), in name order,
/// each with the count of its counted checkpoints and its
/// newest counted sequence, from the sequence slots alone.
/// No manifest is loaded, so a damaged manifest cannot fail
/// the listing, and no lock is taken and the high-water mark
/// is never read. The census refuses the whole listing on a
/// directory in the sessions directory whose name fails the
/// session id rules, and ignores entries that do not stand
/// as directories. A store root that does not stand at all
/// refuses in the NotFound family.
pub fn list_sessions(store: &Path) -> Result<Vec<SessionInfo>> {
    match fs::symlink_metadata(store) {
        Ok(_) => {}
        Err(exc) if exc.kind() == io::ErrorKind::NotFound => {
            return Err(Error::NotFound(format!(
                "the store at {} does not stand",
                store.display()
            )));
        }
        Err(exc) => {
            return Err(Error::wayside(format!(
                "the store at {} cannot be read, {exc}",
                store.display()
            )));
        }
    }
    let mut result = Vec::new();
    for name in sessions_census(store)? {
        let slots = sequence_slots(store, &name);
        result.push(SessionInfo {
            count: slots.len() as u64,
            newest: slots.last().map(|(sequence, _)| *sequence),
            name,
        });
    }
    Ok(result)
}

/// Return sequence and created_at for each published
/// checkpoint in order.
pub fn list_checkpoints(store: &Path, session: &str) -> Result<Vec<CheckpointInfo>> {
    validate_session_id(session)?;
    check_session_links(store, session)?;
    require_session(store, session)?;
    let mut result = Vec::new();
    for sequence in published_sequences(store, session) {
        let manifest = load_manifest(store, session, sequence)?;
        result.push(CheckpointInfo {
            sequence,
            created_at: manifest.created_at,
        });
    }
    Ok(result)
}

/// Return the validated manifest of one checkpoint.
pub fn show(store: &Path, session: &str, sequence: i64) -> Result<Manifest> {
    validate_session_id(session)?;
    validate_sequence(sequence)?;
    load_manifest(store, session, sequence)
}

/// Verify one checkpoint against its own record (WS-17):
/// read the manifest strictly under its own format's rules,
/// then re-read every recorded payload, the files and every
/// database member and the memory document, and fail with the
/// corrupt checkpoint error naming the first payload whose
/// bytes do not match their recorded hash and size. Verify
/// writes nothing and creates nothing and takes no lock, and
/// it returns the manifest of the clean checkpoint.
pub fn verify_checkpoint(store: &Path, session: &str, sequence: i64) -> Result<Manifest> {
    validate_session_id(session)?;
    validate_sequence(sequence)?;
    let manifest = load_manifest(store, session, sequence)?;
    verify_payloads(store, session, sequence, &manifest, false)?;
    Ok(manifest)
}

/// Strictly verify one checkpoint against its own record
/// (WS-25): run every payload and manifest check of
/// verify_checkpoint and also recompute bundle_sha256 from
/// each database entry's verified member bytes in bundle
/// order, failing with Error::Corrupt if any recorded
/// bundle_sha256 disagrees.
pub fn verify_checkpoint_strict(store: &Path, session: &str, sequence: i64) -> Result<Manifest> {
    validate_session_id(session)?;
    validate_sequence(sequence)?;
    let manifest = load_manifest(store, session, sequence)?;
    verify_payloads(store, session, sequence, &manifest, true)?;
    Ok(manifest)
}

/// Compare the recorded databases of two checkpoints of one
/// session (WS-18): read both manifests strictly and no
/// payload bytes, and report for every database path recorded
/// on either side whether the two sides stand equal, stand
/// different, or the path stands on one side only. Compare
/// answers from the record alone and says nothing about what
/// stands in the store now.
pub fn compare_checkpoints(
    store: &Path,
    session: &str,
    first: i64,
    second: i64,
) -> Result<Comparison> {
    compare_impl(store, session, first, session, second, false)
}

/// Compare two checkpoints of one session in full (WS-41):
/// the databases of WS-18 and the files and env and memory
/// and directories sections, every fact from the two
/// manifests alone.
pub fn compare_checkpoints_full(
    store: &Path,
    session: &str,
    first: i64,
    second: i64,
) -> Result<Comparison> {
    compare_impl(store, session, first, session, second, true)
}

/// Compare two checkpoints standing in either session
/// (WS-41), plainly or in full.
pub fn compare_sessions(
    store: &Path,
    first_session: &str,
    first: i64,
    second_session: &str,
    second: i64,
    full: bool,
) -> Result<Comparison> {
    compare_impl(store, first_session, first, second_session, second, full)
}

fn compare_impl(
    store: &Path,
    first_session: &str,
    first: i64,
    second_session: &str,
    second: i64,
    full: bool,
) -> Result<Comparison> {
    validate_session_id(first_session)?;
    validate_session_id(second_session)?;
    validate_sequence(first)?;
    validate_sequence(second)?;
    let first_manifest = load_manifest(store, first_session, first)?;
    let second_manifest = load_manifest(store, second_session, second)?;
    let first_digests: BTreeMap<&str, &str> = first_manifest
        .databases
        .iter()
        .map(|entry| (entry.path.as_str(), entry.bundle_sha256.as_str()))
        .collect();
    let second_digests: BTreeMap<&str, &str> = second_manifest
        .databases
        .iter()
        .map(|entry| (entry.path.as_str(), entry.bundle_sha256.as_str()))
        .collect();
    let mut paths: Vec<&str> = first_digests.keys().copied().collect();
    for path in second_digests.keys() {
        if !first_digests.contains_key(path) {
            paths.push(path);
        }
    }
    paths.sort_unstable();
    let databases = paths
        .iter()
        .map(|path| {
            let standing = match (first_digests.get(path), second_digests.get(path)) {
                (Some(left), Some(right)) if left == right => DatabaseStanding::Equal,
                (Some(_), Some(_)) => DatabaseStanding::Different,
                (Some(_), None) => DatabaseStanding::OnlyFirst,
                (None, Some(_)) => DatabaseStanding::OnlySecond,
                (None, None) => DatabaseStanding::Equal,
            };
            DatabaseComparison {
                path: path.to_string(),
                standing,
            }
        })
        .collect();
    let mut comparison = Comparison {
        session: first_session.to_string(),
        first,
        second_session: second_session.to_string(),
        second,
        databases,
        files: Vec::new(),
        env: Vec::new(),
        memory: None,
        directories: Vec::new(),
    };
    if !full {
        return Ok(comparison);
    }
    // The full sections of WS-41, from the two manifests
    // alone.
    let first_v3 = manifest_is_v3(&first_manifest);
    let second_v3 = manifest_is_v3(&second_manifest);
    let first_files: BTreeMap<&str, &FileEntry> = first_manifest
        .files
        .iter()
        .map(|entry| (entry.path.as_str(), entry))
        .collect();
    let second_files: BTreeMap<&str, &FileEntry> = second_manifest
        .files
        .iter()
        .map(|entry| (entry.path.as_str(), entry))
        .collect();
    let mut file_paths: Vec<&str> = first_files.keys().copied().collect();
    for path in second_files.keys() {
        if !first_files.contains_key(path) {
            file_paths.push(path);
        }
    }
    file_paths.sort_unstable();
    comparison.files = file_paths
        .iter()
        .map(|path| {
            let standing = match (first_files.get(path), second_files.get(path)) {
                (Some(left), Some(right)) => {
                    // The executable flag is part of the
                    // standing only where both sides are /3
                    // records, the one field whose meaning is
                    // format-bound (WS-41).
                    let flag_differs = first_v3 && second_v3 && left.executable != right.executable;
                    if left.sha256 == right.sha256 && left.size == right.size && !flag_differs {
                        DatabaseStanding::Equal
                    } else {
                        DatabaseStanding::Different
                    }
                }
                (Some(_), None) => DatabaseStanding::OnlyFirst,
                (None, Some(_)) => DatabaseStanding::OnlySecond,
                (None, None) => DatabaseStanding::Equal,
            };
            FileComparison {
                path: path.to_string(),
                standing,
            }
        })
        .collect();
    let mut keys: Vec<&str> = first_manifest.env.keys().map(|key| key.as_str()).collect();
    for key in second_manifest.env.keys() {
        if !first_manifest.env.contains_key(key) {
            keys.push(key.as_str());
        }
    }
    keys.sort_unstable();
    comparison.env = keys
        .iter()
        .map(|key| {
            let standing = match (first_manifest.env.get(*key), second_manifest.env.get(*key)) {
                (Some(left), Some(right)) if left == right => DatabaseStanding::Equal,
                (Some(_), Some(_)) => DatabaseStanding::Different,
                (Some(_), None) => DatabaseStanding::OnlyFirst,
                (None, Some(_)) => DatabaseStanding::OnlySecond,
                (None, None) => DatabaseStanding::Equal,
            };
            EnvComparison {
                key: key.to_string(),
                standing,
            }
        })
        .collect();
    comparison.memory = Some(MemoryComparison {
        standing: if first_manifest.memory.sha256 == second_manifest.memory.sha256
            && first_manifest.memory.size == second_manifest.memory.size
        {
            DatabaseStanding::Equal
        } else {
            DatabaseStanding::Different
        },
    });
    let first_dirs: BTreeSet<&str> = first_manifest
        .directories
        .iter()
        .map(|path| path.as_str())
        .collect();
    let second_dirs: BTreeSet<&str> = second_manifest
        .directories
        .iter()
        .map(|path| path.as_str())
        .collect();
    let mut dir_paths: Vec<&str> = first_dirs.iter().copied().collect();
    for path in second_dirs.iter() {
        if !first_dirs.contains(path) {
            dir_paths.push(path);
        }
    }
    dir_paths.sort_unstable();
    comparison.directories = dir_paths
        .iter()
        .map(|path| {
            // A directory standing is a fact about the record
            // and vouches for no stored byte (WS-41), so a
            // path recorded on both sides stands equal and
            // the standing is never Different.
            let standing = match (first_dirs.contains(path), second_dirs.contains(path)) {
                (true, true) => DatabaseStanding::Equal,
                (true, false) => DatabaseStanding::OnlyFirst,
                (false, true) => DatabaseStanding::OnlySecond,
                (false, false) => DatabaseStanding::Equal,
            };
            DirectoryComparison {
                path: path.to_string(),
                standing,
            }
        })
        .collect();
    Ok(comparison)
}
