//! The operations, checkpoint and restore and rewind and fork and the readers.

use crate::capture::{
    bound_error, bundle_names, changed_during_capture, join_rel, new_manifest, publish,
    read_bundle_pass, read_state_tree, readings_agree, temporary_hex, validate_declarations,
    write_entries, StateTreeReader,
};
use crate::envfile::read_env_file;
use crate::errors::{CapturedBundle, Error, Result};
use crate::helpers::{
    hex_lowercase, path_is_link_or_reparse, py_repr, sha256_hex, validate_env, validate_sequence,
    validate_session_id,
};
use crate::model::{
    CheckpointInfo, Comparison, DatabaseComparison, DatabaseEntry, DatabaseMember,
    DatabaseStanding, ForkRef, Manifest,
};
use crate::store::{
    check_session_links, create_checkpoints_dir, load_manifest, locked, no_checkpoint,
    now_isoformat, published_directory_sequences, published_sequences, read_verified,
    require_session, verify_payloads,
};
use crate::{BUNDLE_BOUND, ENV_FILE_NAME, ENV_HEADER, MEMORY_FILE_NAME};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fs;
use std::io;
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
) -> Result<Manifest> {
    validate_session_id(session)?;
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
    let (mut walked, walked_directories) = read_state_tree(state_dir, reader, sources.resume)?;
    // Standing and bound validation against the walked list:
    // each declared path must name a regular file the walk
    // read, and the standing members of each bundle must sum
    // within the bound, all before the lock is taken.
    let mut walked_index: BTreeMap<&str, &[u8]> = BTreeMap::new();
    for (seen, data) in &walked {
        walked_index.entry(seen.as_str()).or_insert(data.as_slice());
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
            if let Some(data) = walked_index.get(name.as_str()) {
                total += data.len() as u128;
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
        for (seen, _) in &walked {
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
    for (rel, data) in &mut walked {
        if member_paths.contains(rel) || shm_paths.contains(rel) {
            *data = Vec::new();
        }
    }
    let _lock = locked(store)?;
    check_session_links(store, session)?;
    // The two pass proof of WS-13, under the store lock: read
    // every bundle twice and refuse a bundle whose readings
    // disagree, before any sequence is assigned.
    let mut bundles: Vec<CapturedBundle> = Vec::new();
    for rel in &declared {
        let first = read_bundle_pass(state_dir, rel, reader)?;
        let second = read_bundle_pass(state_dir, rel, reader)?;
        let first_hashes: Vec<String> = first.iter().map(|(_, data)| sha256_hex(data)).collect();
        if !readings_agree(&first, &first_hashes, &second) {
            return Err(changed_during_capture(rel));
        }
        bundles.push((rel.clone(), first, first_hashes));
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
        .filter(|(rel, _)| !member_paths.contains(rel) && !shm_paths.contains(rel))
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
    create_checkpoints_dir(store, session)?;
    let sequences = published_sequences(store, session);
    let directories = published_directory_sequences(store, session);
    let sequence = match directories.last() {
        Some(last) => last.checked_add(1).ok_or_else(|| {
            Error::wayside(format!(
                "session {session} stands at sequence {last} in the \
                 store at {}, and no sequence past it can be \
                 assigned, so the checkpoint is refused",
                store.display()
            ))
        })?,
        None => {
            // No checkpoint stands as a directory yet, so the
            // assignment takes the first slot carrying no counted
            // entry at all, advancing past any damaged slots that
            // predate the history of the session (WS-25).
            let mut candidate = 1;
            while sequences.contains(&candidate) {
                candidate += 1;
            }
            candidate
        }
    };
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
) -> Result<()> {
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
        fs::write(target.join(MEMORY_FILE_NAME), memory)?;
        fs::write(target.join(ENV_FILE_NAME), env_text(&manifest.env))?;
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
    })
}

/// Materialize one checkpoint into the target directory.
/// Every recorded hash is verified before anything is placed,
/// so a corrupt checkpoint leaves the target exactly as it
/// was found.
pub fn restore(store: &Path, session: &str, sequence: i64, target: &Path) -> Result<Manifest> {
    validate_session_id(session)?;
    validate_sequence(sequence)?;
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
    let (entries, memory) = read_verified(store, session, sequence, &manifest)?;
    place(target, &manifest, &entries, &memory)?;
    Ok(manifest)
}

/// Restore a checkpoint that stands earlier than the newest
/// one.
pub fn rewind(store: &Path, session: &str, sequence: i64, target: &Path) -> Result<Manifest> {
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
    restore(store, session, sequence, target)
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
    let forked = Manifest {
        session: new_session.to_string(),
        sequence: 1,
        created_at: now_isoformat(),
        forked_from: Some(ForkRef {
            session: source_session.to_string(),
            sequence: sequence as i128,
        }),
        ..manifest
    };
    publish(store, new_session, 1, &forked, &entries, &memory)?;
    Ok(forked)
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
    validate_session_id(session)?;
    validate_sequence(first)?;
    validate_sequence(second)?;
    let first_manifest = load_manifest(store, session, first)?;
    let second_manifest = load_manifest(store, session, second)?;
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
    Ok(Comparison {
        session: session.to_string(),
        first,
        second,
        databases,
    })
}
