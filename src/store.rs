//! The store, its paths, its lock, and the reading of recorded checkpoints.

use crate::blobs::{blob_standing, hash_stream, manifest_is_v3};
use crate::capture::join_rel;
use crate::errors::{Error, Result, VerifiedBlobPaths, VerifiedPayloads};
use crate::helpers::{hex_lowercase, path_is_link_or_reparse, sha256_hex, validate_session_id};
use crate::manifest::{corrupt, validate_manifest};
use crate::model::Manifest;
use crate::reader::{duplicate_key_of, StrictValue};
use crate::{
    BLOBS_LOCK_NAME, CHECKPOINTS_NAME, FILES_NAME, LOCK_NAME, MANIFEST_NAME, MEMORY_NAME,
    NEXT_SEQUENCE_NAME, SESSIONS_NAME,
};
use sha2::{Digest, Sha256};
use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;

/// The current instant in the shape Python's isoformat writes
/// for a UTC datetime: a T separator, a +00:00 offset, and a six
/// digit fraction present exactly when the microsecond part is
/// nonzero.
pub(crate) fn now_isoformat() -> String {
    let now = chrono::Utc::now();
    let base = now.format("%Y-%m-%dT%H:%M:%S").to_string();
    let micros = now.timestamp_subsec_micros();
    if micros == 0 {
        format!("{base}+00:00")
    } else {
        format!("{base}.{micros:06}+00:00")
    }
}

pub(crate) fn sessions_dir(root: &Path) -> PathBuf {
    root.join(SESSIONS_NAME)
}

pub(crate) fn session_dir(root: &Path, session: &str) -> PathBuf {
    sessions_dir(root).join(session)
}

pub(crate) fn checkpoints_dir(root: &Path, session: &str) -> PathBuf {
    session_dir(root, session).join(CHECKPOINTS_NAME)
}

pub(crate) fn write_and_sync(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::File::create(path)?;
    io::Write::write_all(&mut file, bytes)?;
    file.sync_all()
}

pub(crate) fn sync_dir(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        let handle = fs::File::open(dir)?;
        handle.sync_all()?;
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
    Ok(())
}

pub(crate) fn create_checkpoints_dir(root: &Path, session: &str) -> Result<()> {
    let dir = checkpoints_dir(root, session);
    fs::create_dir_all(&dir).map_err(|exc| {
        Error::wayside(format!(
            "the store at {} cannot be written, {exc}",
            root.display()
        ))
    })
}

pub(crate) fn sequence_name(sequence: i64) -> String {
    format!("{sequence:06}")
}

fn checkpoint_dir(root: &Path, session: &str, sequence: i64) -> PathBuf {
    checkpoints_dir(root, session).join(sequence_name(sequence))
}

fn refuse_store_link(path: &Path, what: &str) -> Result<()> {
    if path_is_link_or_reparse(path) {
        Err(Error::Corrupt(format!(
            "the store is corrupt, {what} at {} is a symbolic link, \
             and the store holds only real directories and regular files",
            path.display()
        )))
    } else {
        Ok(())
    }
}

/// Refuse a planted link at any store component above a
/// checkpoint. The store's own writer creates only real
/// directories inside the store, so a symbolic link standing
/// where the store keeps a session is damage, and following it
/// would write checkpoints outside the store or read outside
/// bytes as authoritative ones.
pub(crate) fn check_session_links(root: &Path, session: &str) -> Result<()> {
    refuse_store_link(&sessions_dir(root), "the sessions directory")?;
    refuse_store_link(
        &session_dir(root, session),
        &format!("the directory of session {session}"),
    )?;
    refuse_store_link(
        &checkpoints_dir(root, session),
        &format!("the checkpoints directory of session {session}"),
    )?;
    Ok(())
}

fn check_checkpoint_links(root: &Path, session: &str, sequence: i64) -> Result<()> {
    check_session_links(root, session)?;
    let ck = checkpoint_dir(root, session, sequence);
    refuse_store_link(&ck, &format!("checkpoint {sequence} of session {session}"))?;
    refuse_links_below(&ck, session, sequence)?;
    Ok(())
}

/// Walk one checkpoint directory refusing every link found, in
/// the shape of the Python walk: a directory that cannot be
/// listed is passed over in silence, as the Python walk with no
/// error callback passed over it.
fn refuse_links_below(dir: &Path, session: &str, sequence: i64) -> Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return Ok(()),
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        refuse_store_link(
            &path,
            &format!("an entry of checkpoint {sequence} of session {session}"),
        )?;
        let is_dir = fs::metadata(&path)
            .map(|meta| meta.is_dir())
            .unwrap_or(false);
        if is_dir {
            refuse_links_below(&path, session, sequence)?;
        }
    }
    Ok(())
}

pub(crate) struct StoreLock {
    file: fs::File,
}

impl Drop for StoreLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

#[cfg(unix)]
fn is_nofollow_error(err: &io::Error) -> bool {
    let raw = err.raw_os_error();
    if raw == Some(libc::ELOOP) {
        return true;
    }
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly"
    ))]
    if raw == Some(libc::EFTYPE) {
        return true;
    }
    false
}

/// Take the exclusive lock on the store lock file using the
/// standard library lock API, creating the store root and the
/// lock file when they do not stand (WS-25). On Unix, open
/// wayside.lock with O_NOFOLLOW and verify that the locked file
/// descriptor still matches the device and inode standing at
/// wayside.lock so an unlinked or replaced lock file is retried
/// rather than held in isolation, and on Windows omit delete
/// sharing and verify post-lock that no reparse point stands at
/// wayside.lock.
pub(crate) fn locked(root: &Path) -> Result<StoreLock> {
    locked_named(root, LOCK_NAME, "the lock file", false)
}

/// Take the blobs lock (WS-37) in shared mode where `shared`
/// stands and in exclusive mode otherwise, through the same
/// verified form as the store lock. The store lock is always
/// taken first by the caller, so the acquisition order is the
/// store lock then the blobs lock on every path that takes
/// both.
pub(crate) fn locked_blobs(root: &Path, shared: bool) -> Result<StoreLock> {
    locked_named(root, BLOBS_LOCK_NAME, "the blobs lock file", shared)
}

fn locked_named(root: &Path, lock_name: &str, label: &str, shared: bool) -> Result<StoreLock> {
    let lock_path = root.join(lock_name);
    let open_err = |exc: io::Error| {
        Error::wayside(format!(
            "the store at {} cannot be opened, {exc}",
            root.display()
        ))
    };
    fs::create_dir_all(root).map_err(open_err)?;
    for _ in 0..16 {
        if let Some(lock) = lock_attempt(root, &lock_path, label, shared)? {
            return Ok(lock);
        }
    }
    Err(open_err(io::Error::other(format!(
        "{lock_name} changed repeatedly while acquiring the lock"
    ))))
}

/// One attempt at the store lock in the shape locked retries.
/// Ok(Some(lock)) when the lock stands held and verified
/// against the name, Ok(None) when the lock file changed under
/// the attempt on Unix (it was unlinked or replaced between the
/// open and the lock, so the descriptor just locked is not the
/// file at the name) and the caller retries against the name
/// as it now stands, and Err for every refusal: a link or
/// reparse point at the lock name, an open or metadata
/// failure, or a link standing at the name after the lock.
fn lock_attempt(
    root: &Path,
    lock_path: &Path,
    label: &str,
    shared: bool,
) -> Result<Option<StoreLock>> {
    let open_err = |exc: io::Error| {
        Error::wayside(format!(
            "the store at {} cannot be opened, {exc}",
            root.display()
        ))
    };
    let link_err = || {
        Error::Corrupt(format!(
            "the store is corrupt, {label} at {} is a symbolic link, \
             and the store holds only real directories and regular files",
            lock_path.display()
        ))
    };
    if path_is_link_or_reparse(lock_path) {
        return Err(link_err());
    }
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ | FILE_SHARE_WRITE, omitting FILE_SHARE_DELETE.
        options.share_mode(0x0000_0001 | 0x0000_0002);
    }
    let file = match options.open(lock_path) {
        Ok(file) => file,
        Err(err) => {
            #[cfg(unix)]
            if is_nofollow_error(&err) || path_is_link_or_reparse(lock_path) {
                return Err(link_err());
            }
            #[cfg(not(unix))]
            if path_is_link_or_reparse(lock_path) {
                return Err(link_err());
            }
            return Err(open_err(err));
        }
    };
    if shared {
        file.lock_shared().map_err(open_err)?;
    } else {
        file.lock().map_err(open_err)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let held = match file.metadata() {
            Ok(meta) => meta,
            Err(err) => {
                let _ = file.unlock();
                return Err(open_err(err));
            }
        };
        match fs::symlink_metadata(lock_path) {
            Ok(current)
                if !current.file_type().is_symlink()
                    && held.dev() == current.dev()
                    && held.ino() == current.ino() =>
            {
                Ok(Some(StoreLock { file }))
            }
            Ok(current) if current.file_type().is_symlink() => {
                let _ = file.unlock();
                Err(link_err())
            }
            Ok(_) => {
                let _ = file.unlock();
                Ok(None)
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                let _ = file.unlock();
                Ok(None)
            }
            Err(err) => {
                let _ = file.unlock();
                Err(open_err(err))
            }
        }
    }
    #[cfg(not(unix))]
    {
        if path_is_link_or_reparse(lock_path) {
            let _ = file.unlock();
            return Err(link_err());
        }
        Ok(Some(StoreLock { file }))
    }
}

fn is_sequence_dir_name(name: &str) -> bool {
    name.len() >= 6 && name.chars().all(|c| c.is_ascii_digit())
}

/// One pass over a session's checkpoint names, yielding each
/// counted sequence beside whether its entry stands as a
/// directory. Entry inspection uses symlink metadata via
/// entry.file_type() rather than following Path::is_dir()
/// (WS-25), so a broken symbolic link or regular file standing
/// at a canonical positive sequence name counts here and
/// surfaces as store corruption when read rather than hiding
/// from list. Residue under a temporary name, alias spellings
/// with extra leading zeros, and the canonical spelling of
/// zero never count (WS-A56).
pub(crate) fn sequence_slots(root: &Path, session: &str) -> Vec<(i64, bool)> {
    let ck_dir = checkpoints_dir(root, session);
    let entries = match fs::read_dir(&ck_dir) {
        Ok(entries) => entries,
        Err(_) => return Vec::new(),
    };
    let mut slots = Vec::new();
    for entry in entries.flatten() {
        if entry.file_type().is_err() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_sequence_dir_name(&name) {
            if let Ok(sequence) = name.parse::<i64>() {
                if sequence >= 1 && name == sequence_name(sequence) {
                    slots.push((sequence, entry.path().is_dir()));
                }
            }
        }
    }
    slots.sort_unstable();
    slots
}

/// The published sequences of a session, in order, every
/// counted slot, damaged or sound, so the readers surface a
/// damaged slot as corruption instead of hiding it (WS-25).
pub(crate) fn published_sequences(root: &Path, session: &str) -> Vec<i64> {
    sequence_slots(root, session)
        .into_iter()
        .map(|(sequence, _)| sequence)
        .collect()
}

/// The published sequences standing as directories, in order.
/// These are the slots a new assignment builds on. A damaged
/// slot counts for the readers but is not a checkpoint, so the
/// assignment in checkpoint_inner takes its next sequence from
/// the last directory standing and publish judges that exact
/// name, link arm first, rather than the damage silently
/// pushing the assignment past the slot it occupies (WS-25).
pub(crate) fn published_directory_sequences(root: &Path, session: &str) -> Vec<i64> {
    sequence_slots(root, session)
        .into_iter()
        .filter(|(_, stands_as_directory)| *stands_as_directory)
        .map(|(sequence, _)| sequence)
        .collect()
}

/// The sessions census of WS-40, the enumeration the
/// sessions listing and the garbage collection of WS-38
/// share. Returns the names of the sessions standing in the
/// store, in name order. An entry that does not stand as a
/// directory is ignored, because it cannot hold a checkpoint.
/// A directory whose name fails the session id rules refuses
/// the whole census as corrupt store state, because only a
/// directory can hide checkpoints from the census. A sessions
/// directory that does not stand yields no sessions.
pub(crate) fn sessions_census(root: &Path) -> Result<Vec<String>> {
    let dir = sessions_dir(root);
    refuse_store_link(&dir, "the sessions directory")?;
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(_) => return Ok(Vec::new()),
    };
    let read_err = |exc: io::Error| {
        Error::wayside(format!(
            "the store at {} cannot be read, {exc}",
            root.display()
        ))
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(read_err)?;
        let file_type = entry.file_type().map_err(read_err)?;
        if !file_type.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if validate_session_id(&name).is_err() {
            return Err(Error::Corrupt(format!(
                "the store is corrupt, a directory named {name} stands in \
                 the sessions directory at {}, and the name of a session \
                 directory must be a session id",
                dir.display()
            )));
        }
        names.push(name);
    }
    names.sort();
    Ok(names)
}

/// The path of a session's next_sequence high-water mark
/// (WS-39), inside the session directory beside its
/// checkpoints directory.
pub(crate) fn mark_path(root: &Path, session: &str) -> PathBuf {
    session_dir(root, session).join(NEXT_SEQUENCE_NAME)
}

fn parse_mark(body: &str) -> Option<i128> {
    if body.is_empty() || !body.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    match body.parse::<i128>() {
        Ok(value) if value >= 1 => Some(value),
        _ => None,
    }
}

/// Read a session's high-water mark (WS-39), under the store
/// lock at a writing seat. Absence is the legacy case and
/// reads as None. A mark standing as a link, or standing as
/// something other than a regular file, or holding anything
/// other than a positive integer, refuses as corrupt naming
/// the file, because a store record the writer cannot read
/// is damage and silently deriving past it would hide the
/// damage. Readers never call this. The mark is read at
/// i128 width because a session that has published at the
/// top of the sequence range carries a mark one past it,
/// which no i64 holds.
pub(crate) fn read_mark(root: &Path, session: &str) -> Result<Option<i128>> {
    let path = mark_path(root, session);
    let meta = match fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(_) => return Ok(None),
    };
    if meta.file_type().is_symlink() {
        return Err(Error::Corrupt(format!(
            "the store is corrupt, the next sequence record at {} is a symbolic link, \
             and the store holds only real directories and regular files",
            path.display()
        )));
    }
    if !meta.is_file() {
        return Err(Error::Corrupt(format!(
            "the store is corrupt, the next sequence record at {} does not stand \
             as a regular file, so no sequence can be assigned from it",
            path.display()
        )));
    }
    let text = fs::read_to_string(&path).map_err(|exc| {
        Error::wayside(format!(
            "the store at {} cannot be read, {exc}",
            root.display()
        ))
    })?;
    let body = text.strip_suffix('\n').unwrap_or(&text);
    match parse_mark(body) {
        Some(value) => Ok(Some(value)),
        None => Err(Error::Corrupt(format!(
            "the store is corrupt, the next sequence record at {} does not hold \
             a positive integer, so no sequence can be assigned from it",
            path.display()
        ))),
    }
}

/// Write a session's high-water mark (WS-39), decimal text
/// with a trailing newline, written and synced under the
/// store lock.
pub(crate) fn write_mark(root: &Path, session: &str, next: i128) -> Result<()> {
    let write_err = |exc: io::Error| {
        Error::wayside(format!(
            "the store at {} cannot be written, {exc}",
            root.display()
        ))
    };
    let dir = session_dir(root, session);
    fs::create_dir_all(&dir).map_err(write_err)?;
    write_and_sync(&mark_path(root, session), format!("{next}\n").as_bytes()).map_err(write_err)?;
    sync_dir(&dir).map_err(write_err)?;
    Ok(())
}

/// The standing derivation of a session's next sequence
/// (WS-4, WS-25): the last directory-standing sequence plus
/// one, or the first slot carrying no counted entry where no
/// checkpoint stands as a directory. `what` names the
/// operation the refusal sentence refuses.
pub(crate) fn derived_sequence(root: &Path, session: &str, what: &str) -> Result<i64> {
    let directories = published_directory_sequences(root, session);
    match directories.last() {
        Some(last) => last.checked_add(1).ok_or_else(|| {
            Error::wayside(format!(
                "session {session} stands at sequence {last} in the \
                 store at {}, and no sequence past it can be \
                 assigned, so {what} is refused",
                root.display()
            ))
        }),
        None => {
            let counted = published_sequences(root, session);
            let mut candidate = 1;
            while counted.contains(&candidate) {
                candidate += 1;
            }
            Ok(candidate)
        }
    }
}

/// Assign the next sequence for a session (WS-39), under the
/// store lock at a writing seat: the greater of the mark,
/// where one stands, and the standing derivation, so a
/// damaged-low mark can never reuse a number. The assignment
/// itself writes nothing. The mark advances at
/// advance_mark, as the publication of the assignment
/// completes under the same lock hold, so a writer killed
/// or refused before publication leaves the mark where it
/// stood and the standing derivation, which derives from
/// what stands, covers the unpublished number.
pub(crate) fn assign_sequence(root: &Path, session: &str, what: &str) -> Result<i64> {
    let derived = derived_sequence(root, session, what)?;
    let assigned = match read_mark(root, session)? {
        Some(mark) => (derived as i128).max(mark),
        None => derived as i128,
    };
    if assigned > i64::MAX as i128 {
        return Err(Error::wayside(format!(
            "session {session} stands at sequence {} in the \
             store at {}, and no sequence past it can be \
             assigned, so {what} is refused",
            i64::MAX,
            root.display()
        )));
    }
    Ok(assigned as i64)
}

/// Advance a session's high-water mark past a sequence whose
/// publication has completed (WS-39), under the store lock
/// the writer still holds: the mark is written at the
/// assigned value plus one, so a sequence once published is
/// never assigned again, even after every checkpoint of the
/// session is pruned.
pub(crate) fn advance_mark(root: &Path, session: &str, assigned: i64) -> Result<()> {
    write_mark(root, session, assigned as i128 + 1)
}

pub(crate) fn require_session(root: &Path, session: &str) -> Result<()> {
    if session_dir(root, session).is_dir() {
        Ok(())
    } else {
        Err(Error::NotFound(format!(
            "session {session} is not in the store at {}",
            root.display()
        )))
    }
}

/// The no checkpoint refusal: the one statement of the sentence
/// every operation answers when a session holds no checkpoint of
/// the named sequence in this store.
pub(crate) fn no_checkpoint(root: &Path, session: &str, sequence: i64) -> Error {
    Error::NotFound(format!(
        "session {session} holds no checkpoint {sequence} in the store at {}",
        root.display()
    ))
}

/// The corrupt checkpoint refusal (WS-A52): the one statement
/// of the prefix every refusal that names a checkpoint corrupt
/// from the payload reading family opens with, the sequence
/// and the session named, with the caller's tail stating what
/// stands corrupt about it.
fn corrupt_checkpoint(session: &str, sequence: i64, tail: &str) -> Error {
    Error::Corrupt(format!(
        "checkpoint {sequence} of session {session} is corrupt, {tail}"
    ))
}

/// Read and strictly validate one manifest, changing nothing
/// on disk.
pub(crate) fn load_manifest(root: &Path, session: &str, sequence: i64) -> Result<Manifest> {
    let ck = checkpoint_dir(root, session, sequence);
    check_checkpoint_links(root, session, sequence)?;
    let path = ck.join(MANIFEST_NAME);
    if !path.is_file() {
        if let Ok(meta) = fs::symlink_metadata(&ck) {
            if meta.is_dir() {
                return Err(corrupt_checkpoint(
                    session,
                    sequence,
                    "its manifest is missing or is not a regular file, \
                     so the checkpoint cannot be read",
                ));
            }
            return Err(corrupt_checkpoint(
                session,
                sequence,
                "its sequence entry in the store is not a directory, \
                 so the checkpoint cannot be read",
            ));
        }
        return Err(no_checkpoint(root, session, sequence));
    }
    let raw_bytes =
        fs::read(&path).map_err(|exc| corrupt(&path, &format!("it cannot be read, {exc}")))?;
    let raw = String::from_utf8(raw_bytes).map_err(|exc| {
        corrupt(
            &path,
            &format!("it is not valid UTF-8 text, {}", exc.utf8_error()),
        )
    })?;
    let data: StrictValue = serde_json::from_str(&raw).map_err(|exc| {
        let text = exc.to_string();
        if let Some(key) = duplicate_key_of(&text) {
            corrupt(&path, &format!("it repeats the key {key}"))
        } else if text.contains("recursion limit") {
            corrupt(&path, "it nests too deeply to be read")
        } else {
            corrupt(&path, &format!("it is not valid JSON, {text}"))
        }
    })?;
    validate_manifest(&data, &path, session, sequence)
}

/// Read one recorded byte string from its path inside a
/// checkpoint and check it against its recorded hash and
/// size. The subject phrase names the byte string in the
/// refusal tails: the payload for a recorded path, or the
/// memory document.
fn read_recorded(
    path: &Path,
    session: &str,
    sequence: i64,
    subject: &str,
    sha256: &str,
    size: i128,
) -> Result<Vec<u8>> {
    if !path.is_file() {
        return Err(corrupt_checkpoint(
            session,
            sequence,
            &format!("{subject} is missing or is not a regular file"),
        ));
    }
    let data = fs::read(path).map_err(|exc| {
        corrupt_checkpoint(
            session,
            sequence,
            &format!("{subject} cannot be read, {exc}"),
        )
    })?;
    if data.len() as i128 != size || sha256_hex(&data) != sha256 {
        return Err(corrupt_checkpoint(
            session,
            sequence,
            &format!("{subject} does not match its recorded hash and size"),
        ));
    }
    Ok(data)
}

/// Read one blob of a wayside-checkpoint/3 checkpoint and
/// check it against its recorded hash and size, in the
/// refusal family of read_recorded with the same subject
/// phrases, so a missing or damaged blob refuses exactly as
/// a missing or damaged payload refuses (WS-35).
fn read_blob_recorded(
    root: &Path,
    session: &str,
    sequence: i64,
    subject: &str,
    sha256: &str,
    size: i128,
) -> Result<Vec<u8>> {
    let path = match blob_standing(root, sha256) {
        Some(path) => path,
        None => {
            return Err(corrupt_checkpoint(
                session,
                sequence,
                &format!("{subject} is missing or is not a regular file"),
            ))
        }
    };
    let data = fs::read(&path).map_err(|exc| {
        corrupt_checkpoint(
            session,
            sequence,
            &format!("{subject} cannot be read, {exc}"),
        )
    })?;
    if data.len() as i128 != size || sha256_hex(&data) != sha256 {
        return Err(corrupt_checkpoint(
            session,
            sequence,
            &format!("{subject} does not match its recorded hash and size"),
        ));
    }
    Ok(data)
}

/// Check one blob against its recorded hash and size by
/// streaming it, holding none of its bytes (WS-35).
fn verify_blob_stream(
    root: &Path,
    session: &str,
    sequence: i64,
    subject: &str,
    sha256: &str,
    size: i128,
) -> Result<()> {
    let path = match blob_standing(root, sha256) {
        Some(path) => path,
        None => {
            return Err(corrupt_checkpoint(
                session,
                sequence,
                &format!("{subject} is missing or is not a regular file"),
            ))
        }
    };
    let mut file = fs::File::open(&path).map_err(|exc| {
        corrupt_checkpoint(
            session,
            sequence,
            &format!("{subject} cannot be read, {exc}"),
        )
    })?;
    let (actual_sha, actual_size) = hash_stream(&mut file).map_err(|exc| {
        corrupt_checkpoint(
            session,
            sequence,
            &format!("{subject} cannot be read, {exc}"),
        )
    })?;
    if actual_size as i128 != size || actual_sha != sha256 {
        return Err(corrupt_checkpoint(
            session,
            sequence,
            &format!("{subject} does not match its recorded hash and size"),
        ));
    }
    Ok(())
}

/// Verify one blob by streaming it once and hand back its
/// path: the verified reader of WS-35 that restore and
/// rewind and fork of a /3 checkpoint read through.
fn verify_blob_path(
    root: &Path,
    session: &str,
    sequence: i64,
    subject: &str,
    sha256: &str,
    size: i128,
) -> Result<PathBuf> {
    verify_blob_stream(root, session, sequence, subject, sha256, size)?;
    Ok(blob_standing(root, sha256).expect("a verified blob stands"))
}

/// Read every payload of a wayside-checkpoint/3 checkpoint
/// from its blobs and check each against the manifest, in
/// read_verified's order: the recorded files, then every
/// database member, then the memory document.
fn read_verified_v3(
    root: &Path,
    session: &str,
    sequence: i64,
    manifest: &Manifest,
) -> Result<VerifiedPayloads> {
    let mut entries = Vec::new();
    for entry in &manifest.files {
        let data = read_blob_recorded(
            root,
            session,
            sequence,
            &format!("the payload for {}", entry.path),
            &entry.sha256,
            entry.size,
        )?;
        entries.push((entry.path.clone(), data));
    }
    for database in &manifest.databases {
        for member in &database.members {
            let data = read_blob_recorded(
                root,
                session,
                sequence,
                &format!("the payload for {}", member.path),
                &member.sha256,
                member.size,
            )?;
            entries.push((member.path.clone(), data));
        }
    }
    let memory = read_blob_recorded(
        root,
        session,
        sequence,
        "the memory document",
        &manifest.memory.sha256,
        manifest.memory.size,
    )?;
    Ok((entries, memory))
}

/// Verify every blob of a wayside-checkpoint/3 checkpoint by
/// streaming it, in verify_payloads' order and refusal
/// family, recomputing each bundle digest from the member
/// bytes read from blobs when strict stands (WS-35).
fn verify_payloads_v3(
    root: &Path,
    session: &str,
    sequence: i64,
    manifest: &Manifest,
    strict: bool,
) -> Result<()> {
    for entry in &manifest.files {
        verify_blob_stream(
            root,
            session,
            sequence,
            &format!("the payload for {}", entry.path),
            &entry.sha256,
            entry.size,
        )?;
    }
    for database in &manifest.databases {
        let mut bundle_hasher = strict.then(Sha256::new);
        for member in &database.members {
            if bundle_hasher.is_some() {
                let data = read_blob_recorded(
                    root,
                    session,
                    sequence,
                    &format!("the payload for {}", member.path),
                    &member.sha256,
                    member.size,
                )?;
                if let Some(hasher) = bundle_hasher.as_mut() {
                    hasher.update(&data);
                }
            } else {
                verify_blob_stream(
                    root,
                    session,
                    sequence,
                    &format!("the payload for {}", member.path),
                    &member.sha256,
                    member.size,
                )?;
            }
        }
        if let Some(hasher) = bundle_hasher {
            let actual = hex_lowercase(&hasher.finalize());
            if actual != database.bundle_sha256 {
                return Err(corrupt_checkpoint(
                    session,
                    sequence,
                    &format!(
                        "the bundle digest for {} does not match its recorded members",
                        database.path
                    ),
                ));
            }
        }
    }
    verify_blob_stream(
        root,
        session,
        sequence,
        "the memory document",
        &manifest.memory.sha256,
        manifest.memory.size,
    )?;
    Ok(())
}

/// Verify every blob of a wayside-checkpoint/3 checkpoint by
/// streaming each once, and return the blob paths the
/// materializer places from, in manifest order (WS-35).
pub(crate) fn read_verified_paths(
    root: &Path,
    session: &str,
    sequence: i64,
    manifest: &Manifest,
) -> Result<VerifiedBlobPaths> {
    #[cfg(windows)]
    for directory in &manifest.directories {
        if crate::manifest::path_has_windows_hazard(directory) {
            return Err(corrupt_checkpoint(
                session,
                sequence,
                &format!(
                    "the recorded directory {} is not a valid Windows path",
                    crate::helpers::py_repr(directory)
                ),
            ));
        }
    }
    let mut entries = Vec::new();
    for entry in &manifest.files {
        let path = verify_blob_path(
            root,
            session,
            sequence,
            &format!("the payload for {}", entry.path),
            &entry.sha256,
            entry.size,
        )?;
        entries.push((entry.path.clone(), path, entry.executable));
    }
    for database in &manifest.databases {
        for member in &database.members {
            let path = verify_blob_path(
                root,
                session,
                sequence,
                &format!("the payload for {}", member.path),
                &member.sha256,
                member.size,
            )?;
            entries.push((member.path.clone(), path, member.executable));
        }
    }
    let memory = verify_blob_path(
        root,
        session,
        sequence,
        "the memory document",
        &manifest.memory.sha256,
        manifest.memory.size,
    )?;
    Ok((entries, memory))
}

/// Read one payload of a checkpoint from its files area and
/// check it against its recorded hash and size.
fn read_payload(
    ck: &Path,
    session: &str,
    sequence: i64,
    rel: &str,
    sha256: &str,
    size: i128,
) -> Result<Vec<u8>> {
    #[cfg(windows)]
    if crate::manifest::path_has_windows_hazard(rel) {
        return Err(corrupt_checkpoint(
            session,
            sequence,
            &format!(
                "the recorded path {} is not a valid Windows path",
                crate::helpers::py_repr(rel)
            ),
        ));
    }
    read_recorded(
        &join_rel(&ck.join(FILES_NAME), rel),
        session,
        sequence,
        &format!("the payload for {rel}"),
        sha256,
        size,
    )
}

/// Read every payload of a checkpoint and check it against the
/// manifest: the recorded files, then every database member,
/// then the memory document. Returns the payload entries as
/// relative path and bytes pairs in that order together with
/// the memory bytes. Nothing is placed anywhere by this read,
/// so a caller can verify a whole checkpoint before it writes
/// a single byte of it.
pub(crate) fn read_verified(
    root: &Path,
    session: &str,
    sequence: i64,
    manifest: &Manifest,
) -> Result<VerifiedPayloads> {
    #[cfg(windows)]
    for directory in &manifest.directories {
        if crate::manifest::path_has_windows_hazard(directory) {
            return Err(corrupt_checkpoint(
                session,
                sequence,
                &format!(
                    "the recorded directory {} is not a valid Windows path",
                    crate::helpers::py_repr(directory)
                ),
            ));
        }
    }
    if manifest_is_v3(manifest) {
        return read_verified_v3(root, session, sequence, manifest);
    }
    let ck = checkpoint_dir(root, session, sequence);
    let mut entries = Vec::new();
    for entry in &manifest.files {
        let data = read_payload(
            &ck,
            session,
            sequence,
            &entry.path,
            &entry.sha256,
            entry.size,
        )?;
        entries.push((entry.path.clone(), data));
    }
    for database in &manifest.databases {
        for member in &database.members {
            let data = read_payload(
                &ck,
                session,
                sequence,
                &member.path,
                &member.sha256,
                member.size,
            )?;
            entries.push((member.path.clone(), data));
        }
    }
    let memory = read_recorded(
        &ck.join(MEMORY_NAME),
        session,
        sequence,
        "the memory document",
        &manifest.memory.sha256,
        manifest.memory.size,
    )?;
    Ok((entries, memory))
}

/// Check every payload of a checkpoint against the manifest
/// without holding the payloads, checking the recorded files,
/// then every database member, then the memory document, with
/// each payload's bytes dropped before the next one is read.
/// The non-strict refusals, their order, and the first payload
/// named stand as read_verified's own, while strict verification
/// additionally checks each database bundle digest, and
/// read_verified keeps its returning form for the callers that
/// place the bytes it reads.
pub(crate) fn verify_payloads(
    root: &Path,
    session: &str,
    sequence: i64,
    manifest: &Manifest,
    strict: bool,
) -> Result<()> {
    #[cfg(windows)]
    for directory in &manifest.directories {
        if crate::manifest::path_has_windows_hazard(directory) {
            return Err(corrupt_checkpoint(
                session,
                sequence,
                &format!(
                    "the recorded directory {} is not a valid Windows path",
                    crate::helpers::py_repr(directory)
                ),
            ));
        }
    }
    if manifest_is_v3(manifest) {
        return verify_payloads_v3(root, session, sequence, manifest, strict);
    }
    let ck = checkpoint_dir(root, session, sequence);
    for entry in &manifest.files {
        read_payload(
            &ck,
            session,
            sequence,
            &entry.path,
            &entry.sha256,
            entry.size,
        )?;
    }
    for database in &manifest.databases {
        let mut bundle_hasher = strict.then(Sha256::new);
        for member in &database.members {
            let data = read_payload(
                &ck,
                session,
                sequence,
                &member.path,
                &member.sha256,
                member.size,
            )?;
            if let Some(hasher) = bundle_hasher.as_mut() {
                hasher.update(&data);
            }
        }
        if let Some(hasher) = bundle_hasher {
            let actual = hex_lowercase(&hasher.finalize());
            if actual != database.bundle_sha256 {
                return Err(corrupt_checkpoint(
                    session,
                    sequence,
                    &format!(
                        "the bundle digest for {} does not match its recorded members",
                        database.path
                    ),
                ));
            }
        }
    }
    read_recorded(
        &ck.join(MEMORY_NAME),
        session,
        sequence,
        "the memory document",
        &manifest.memory.sha256,
        manifest.memory.size,
    )?;
    Ok(())
}
