//! The content-addressed blob store of WS-29: the streaming
//! writer that stages a payload under a temporary name inside
//! blobs and renames it into its fan-out address, the clone
//! or copy materializer of WS-31, and the streaming hash the
//! verified readers and the capture bracket share. The low
//! level functions return io results, and the operation
//! boundaries wrap failures in their standing named messages,
//! as the rest of the store's machinery does.

use crate::helpers::{hex_lowercase, path_is_link_or_reparse};
use crate::store::sync_dir;
use crate::{BLOBS_NAME, FORMAT_V3};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// The chunk size of every streaming read and copy in the
/// blob machinery (WS-30, WS-31).
pub(crate) const STREAM_CHUNK: usize = 65536;

/// The directory the blob store stands in at the store root.
pub(crate) fn blobs_dir(root: &Path) -> PathBuf {
    root.join(BLOBS_NAME)
}

/// The address of one blob: the fan-out directory named by
/// the first two characters of the recorded hash, holding
/// the file named by the remaining sixty-two (WS-29).
pub(crate) fn blob_path(root: &Path, sha256: &str) -> PathBuf {
    blobs_dir(root).join(&sha256[..2]).join(&sha256[2..])
}

/// Whether the store stands initialized for v3 (WS-29): the
/// blobs directory stands at the store root as a directory
/// and not as a link.
pub(crate) fn store_is_v3_initialized(root: &Path) -> bool {
    match fs::symlink_metadata(blobs_dir(root)) {
        Ok(meta) => meta.is_dir() && !meta.file_type().is_symlink(),
        Err(_) => false,
    }
}

/// Whether the manifest's format value names
/// wayside-checkpoint/3, the reader branch of WS-29 every
/// reader dispatches on.
pub(crate) fn manifest_is_v3(manifest: &crate::model::Manifest) -> bool {
    manifest.format == FORMAT_V3
}

/// The path of the blob standing at one address, when a
/// regular file and not a link stands there.
pub(crate) fn blob_standing(root: &Path, sha256: &str) -> Option<PathBuf> {
    let path = blob_path(root, sha256);
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() => Some(path),
        _ => None,
    }
}

/// Hash and count a byte stream in chunks of STREAM_CHUNK,
/// the one streaming hash the capture bracket, the blob
/// readers, and the fork ingest share.
pub(crate) fn hash_stream<R: Read>(reader: &mut R) -> io::Result<(String, u64)> {
    let mut hasher = Sha256::new();
    let mut total: u64 = 0;
    let mut buffer = [0u8; STREAM_CHUNK];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        total += read as u64;
    }
    Ok((hex_lowercase(&hasher.finalize()), total))
}

/// Stand the blobs directory at the store root, creating it
/// when it does not stand, and refuse to write through a
/// link standing at its name.
fn ensure_blobs_dir(root: &Path) -> io::Result<PathBuf> {
    let dir = blobs_dir(root);
    fs::create_dir_all(&dir)?;
    if path_is_link_or_reparse(&dir) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "the blob store directory at {} is a link, so blobs \
                 will not be written through it",
                dir.display()
            ),
        ));
    }
    Ok(dir)
}

/// One payload streaming into the blob store: its bytes land
/// under a temporary name inside blobs while its hash and
/// size are computed, and finish renames the staging into
/// its address or drops it when the address already stands
/// (WS-29). A writer dropped unfinished removes its staging,
/// so a refused capture leaves no staging of its own behind.
pub(crate) struct BlobWriter {
    temp_path: PathBuf,
    file: fs::File,
    hasher: Sha256,
    extra: Option<Sha256>,
    count: u64,
    finished: bool,
}

impl BlobWriter {
    /// Open a staging writer inside the store's blobs
    /// directory. With track_extra standing, every chunk also
    /// feeds a second hasher, the bundle digest seat the
    /// capture bracket of WS-30 reads back.
    pub(crate) fn new(root: &Path, track_extra: bool) -> io::Result<BlobWriter> {
        let dir = ensure_blobs_dir(root)?;
        let temp_path = dir.join(format!(".tmp-{}", crate::capture::temporary_hex()));
        let file = fs::File::create(&temp_path)?;
        Ok(BlobWriter {
            temp_path,
            file,
            hasher: Sha256::new(),
            extra: track_extra.then(Sha256::new),
            count: 0,
            finished: false,
        })
    }

    /// Write one chunk of the payload into the staging,
    /// feeding the hashers as it passes.
    pub(crate) fn write_chunk(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file.write_all(bytes)?;
        self.hasher.update(bytes);
        if let Some(extra) = self.extra.as_mut() {
            extra.update(bytes);
        }
        self.count += bytes.len() as u64;
        Ok(())
    }

    /// The digest of the second hasher, when this writer
    /// tracks one.
    pub(crate) fn extra_digest(&self) -> Option<String> {
        self.extra
            .as_ref()
            .map(|hasher| hex_lowercase(&hasher.clone().finalize()))
    }

    /// The hash and size the stream has computed so far.
    pub(crate) fn digest(&self) -> (String, u64) {
        (hex_lowercase(&self.hasher.clone().finalize()), self.count)
    }

    /// Finish the payload: sync the staging, then rename it
    /// into its address and stand it read-only, or drop the
    /// staging when a finished blob already stands at the
    /// address, which is never rewritten (WS-29). Returns the
    /// payload's hash, its size, and its address.
    pub(crate) fn finish(mut self, root: &Path) -> io::Result<(String, u64, PathBuf)> {
        self.file.sync_all()?;
        let (sha, count) = self.digest();
        let path = blob_path(root, &sha);
        if let Ok(meta) = fs::symlink_metadata(&path) {
            if meta.is_file() && !meta.file_type().is_symlink() {
                let _ = fs::remove_file(&self.temp_path);
                self.finished = true;
                return Ok((sha, count, path));
            }
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "the blob address at {} is occupied by something \
                     that is not a regular file",
                    path.display()
                ),
            ));
        }
        let parent = path.parent().expect("a blob address has a parent");
        fs::create_dir_all(parent)?;
        fs::rename(&self.temp_path, &path)?;
        self.finished = true;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o444))?;
        }
        sync_dir(parent)?;
        sync_dir(&blobs_dir(root))?;
        Ok((sha, count, path))
    }
}

impl Drop for BlobWriter {
    fn drop(&mut self) {
        if !self.finished {
            let _ = fs::remove_file(&self.temp_path);
        }
    }
}

/// Copy one file to a destination in chunks of STREAM_CHUNK
/// with the default creation mode and no normalization: the
/// write form of the generated files and the fallback's
/// copy (WS-31).
pub(crate) fn copy_file_plain(source: &Path, dest: &Path) -> io::Result<()> {
    let mut input = fs::File::open(source)?;
    let mut output = fs::File::create(dest)?;
    let mut buffer = [0u8; STREAM_CHUNK];
    loop {
        let read = input.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        output.write_all(&buffer[..read])?;
    }
    output.sync_all()?;
    Ok(())
}

/// The outcome of one platform clone attempt.
enum CloneAttempt {
    Cloned,
    Unsupported,
}

/// Whether an errno names a clone the platform does not
/// support, the fallback signal set of WS-31: EOPNOTSUPP,
/// ENOTSUP, EINVAL, EXDEV, and EPERM, the last standing
/// because the sandbox this build was proven in intercepts
/// the call with it on every filesystem, as the probe
/// preamble of the contract records.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn clone_is_unsupported(code: i32) -> bool {
    code == libc::EOPNOTSUPP
        || code == libc::ENOTSUP
        || code == libc::EINVAL
        || code == libc::EXDEV
        || code == libc::EPERM
}

#[cfg(target_os = "linux")]
fn try_clone(source: &Path, dest: &Path) -> io::Result<CloneAttempt> {
    use std::os::unix::io::AsRawFd;
    let input = fs::File::open(source)?;
    let output = fs::File::create(dest)?;
    let rc = unsafe { libc::ioctl(output.as_raw_fd(), libc::FICLONE, input.as_raw_fd()) };
    if rc == 0 {
        output.sync_all()?;
        return Ok(CloneAttempt::Cloned);
    }
    let err = io::Error::last_os_error();
    match err.raw_os_error() {
        Some(code) if clone_is_unsupported(code) => Ok(CloneAttempt::Unsupported),
        _ => Err(err),
    }
}

#[cfg(target_os = "macos")]
fn try_clone(source: &Path, dest: &Path) -> io::Result<CloneAttempt> {
    use std::os::unix::ffi::OsStrExt;
    // clonefile names a destination that does not stand yet,
    // so a destination this call's own staging created is
    // removed first.
    if fs::symlink_metadata(dest).is_ok() {
        fs::remove_file(dest)?;
    }
    let c_source = std::ffi::CString::new(source.as_os_str().as_bytes()).map_err(|_| {
        io::Error::new(io::ErrorKind::InvalidInput, "the source path carries a NUL")
    })?;
    let c_dest = std::ffi::CString::new(dest.as_os_str().as_bytes()).map_err(|_| {
        io::Error::new(io::ErrorKind::InvalidInput, "the target path carries a NUL")
    })?;
    let rc = unsafe { libc::clonefile(c_source.as_ptr(), c_dest.as_ptr(), 0) };
    if rc == 0 {
        return Ok(CloneAttempt::Cloned);
    }
    let err = io::Error::last_os_error();
    match err.raw_os_error() {
        Some(code) if clone_is_unsupported(code) => Ok(CloneAttempt::Unsupported),
        _ => Err(err),
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn try_clone(_source: &Path, _dest: &Path) -> io::Result<CloneAttempt> {
    Ok(CloneAttempt::Unsupported)
}

/// Stand a materialized file at its normalized mode on
/// Unix, 0o755 where the entry carries the executable bit
/// and 0o644 where it does not (WS-31). On Windows the
/// default creation mode stands, and this does nothing.
fn normalize_mode(path: &Path, executable: bool) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if executable { 0o755 } else { 0o644 };
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    {
        let _ = (path, executable);
    }
    Ok(())
}

/// Materialize one blob at a destination (WS-31): ask the
/// platform to clone the blob's extents, fall back to the
/// streaming copy where the clone answers unsupported, and
/// refuse on every other clone failure. The destination is
/// then normalized, never inheriting the blob's read-only
/// mode and never sharing its inode.
pub(crate) fn materialize_blob(blob: &Path, dest: &Path, executable: bool) -> io::Result<()> {
    match try_clone(blob, dest)? {
        CloneAttempt::Cloned => {}
        CloneAttempt::Unsupported => {
            let _ = fs::remove_file(dest);
            copy_file_plain(blob, dest)?;
        }
    }
    normalize_mode(dest, executable)
}
