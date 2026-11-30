//! The kernel-atomic entry exchange of WS-27, one function
//! with a platform shape per target: renameat2 with
//! RENAME_EXCHANGE on Linux, renamex_np with RENAME_SWAP on
//! macOS, and no primitive on any other platform, where the
//! caller runs the backup rollback for every entry.

use std::io;
use std::path::Path;

/// Exchange two standing entries atomically, so at no
/// instant does either name lack its entry or hold a partial
/// one. Ok(true) reports the swap done. Ok(false) reports the
/// platform offering no swap for this entry, either because
/// the target has no primitive or because the call answered
/// that the exchange is unsupported, and the caller falls
/// back to the backup rollback for the entry. Any other
/// failure of the call is an error.
#[cfg(target_os = "linux")]
pub(crate) fn exchange_entries(one: &Path, two: &Path) -> io::Result<bool> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let c_one = CString::new(one.as_os_str().as_bytes());
    let c_two = CString::new(two.as_os_str().as_bytes());
    let (Ok(c_one), Ok(c_two)) = (c_one, c_two) else {
        return Ok(false);
    };
    let ret = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            c_one.as_ptr(),
            libc::AT_FDCWD,
            c_two.as_ptr(),
            libc::RENAME_EXCHANGE,
        )
    };
    if ret == 0 {
        return Ok(true);
    }
    let exc = io::Error::last_os_error();
    match exc.raw_os_error() {
        Some(code) if code == libc::EINVAL || code == libc::ENOSYS || code == libc::EOPNOTSUPP => {
            Ok(false)
        }
        _ => Err(exc),
    }
}

/// Exchange two standing entries atomically through
/// renamex_np with RENAME_SWAP, the macOS primitive the
/// probe preamble of WS-27 records. An answer of ENOTSUP or
/// EINVAL or ENOSYS reports the swap unsupported for this
/// entry, and the caller falls back to the backup rollback.
#[cfg(target_os = "macos")]
pub(crate) fn exchange_entries(one: &Path, two: &Path) -> io::Result<bool> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let c_one = CString::new(one.as_os_str().as_bytes());
    let c_two = CString::new(two.as_os_str().as_bytes());
    let (Ok(c_one), Ok(c_two)) = (c_one, c_two) else {
        return Ok(false);
    };
    let ret = unsafe { libc::renamex_np(c_one.as_ptr(), c_two.as_ptr(), libc::RENAME_SWAP) };
    if ret == 0 {
        return Ok(true);
    }
    let exc = io::Error::last_os_error();
    match exc.raw_os_error() {
        Some(code) if code == libc::ENOTSUP || code == libc::EINVAL || code == libc::ENOSYS => {
            Ok(false)
        }
        _ => Err(exc),
    }
}

/// No kernel-atomic directory exchange primitive exists on
/// this platform, so every entry takes the backup rollback.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) fn exchange_entries(_one: &Path, _two: &Path) -> io::Result<bool> {
    Ok(false)
}
