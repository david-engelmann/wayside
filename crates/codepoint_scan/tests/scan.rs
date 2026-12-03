//! Integration pins for the workspace codepoint_scan binary.
//!
//! Moved from the root tests/setup.rs in slice WS-S5 when
//! codepoint_scan moved into its own non-published workspace
//! crate under WS-45. The helpers the pins shared with the
//! root suites through tests/common stand self-contained
//! here in the form the dibs scanner crate's pins carry.

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("wayside-scan-test-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(unix)]
fn non_utf8_filename_unsupported(err: &std::io::Error) -> bool {
    // The refusal is named through libc, as the root suites
    // name it, because the errno value is a platform
    // constant that differs across the unixes. EILSEQ is
    // 84 on Linux and 92 on macOS, and macOS APFS also
    // refuses with EPERM. The numbers stood spelled as the
    // Linux values when the pins moved into this crate in
    // WS-S5, and the macOS leg of the hosted gate answered
    // 92 against the spelled 84 and failed both pins at
    // their staging.
    err.raw_os_error() == Some(libc::EILSEQ)
        || (cfg!(target_os = "macos") && err.raw_os_error() == Some(libc::EPERM))
}

#[cfg(unix)]
fn closed_pipe_stdio() -> std::process::Stdio {
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    std::process::Stdio::from(writer)
}

struct ScanOutput {
    status: i32,
    stdout: String,
    stderr: String,
}

fn scan_tree(root: &Path) -> ScanOutput {
    let output = Command::new(env!("CARGO_BIN_EXE_codepoint_scan"))
        .arg(root)
        .output()
        .unwrap();
    ScanOutput {
        status: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

#[test]
fn codepoint_scan_reports_zero_for_the_repo() {
    let result = scan_tree(&repo_root());
    assert_eq!(result.status, 0, "{}", result.stdout);
    assert!(result.stdout.contains("em dash U+2014 count 0"));
    assert!(result.stdout.contains("en dash U+2013 count 0"));
}

#[test]
fn codepoint_scan_counts_an_em_dash() {
    let dir = temp_dir("em-dash");
    std::fs::write(dir.join("note.md"), "a\u{2014}b").unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 1);
    assert!(result.stdout.contains("em dash U+2014 count 1"));
    assert!(result.stdout.contains("note.md"));
}

#[test]
fn codepoint_scan_counts_an_en_dash() {
    let dir = temp_dir("en-dash");
    std::fs::write(dir.join("note.md"), "a\u{2013}b").unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 1);
    assert!(result.stdout.contains("en dash U+2013 count 1"));
}

// WS-P62: the per file report and the independence of the
// two tallies stand pinned by the whole output. A scanner
// whose per file line swapped the two counts, printed the
// tree's totals in the file's place, or tallied each dash
// into both counts passes the standing count pins and
// fails this one.
#[test]
fn codepoint_scan_reports_each_files_counts_and_the_totals() {
    let dir = temp_dir("per-file-counts");
    std::fs::write(dir.join("alpha.md"), "a\u{2014}b\u{2014}c\u{2013}d").unwrap();
    std::fs::write(dir.join("beta.md"), "x\u{2014}y").unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 1);
    let expected = format!(
        "{}: em dash 2, en dash 1\n{}: em dash 1, en dash 0\nem dash U+2014 count 3\nen dash U+2013 count 1\n",
        dir.join("alpha.md").display(),
        dir.join("beta.md").display()
    );
    assert_eq!(result.stdout, expected);
}

// WS-P84: the walk's descent below the root stands pinned
// on the counting side. A scanner that collected only the
// root's own files, or that descended one level and no
// further, passes every standing pin and fails this one.
#[test]
fn codepoint_scan_counts_dashes_below_the_root() {
    let dir = temp_dir("nested-counts");
    std::fs::write(dir.join("clean.md"), "clean").unwrap();
    let sub = dir.join("sub");
    std::fs::create_dir_all(sub.join("deep")).unwrap();
    std::fs::write(sub.join("note.md"), "a\u{2014}b").unwrap();
    std::fs::write(sub.join("deep").join("note.md"), "a\u{2014}b\u{2013}c").unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 1);
    let expected = format!(
        "{}: em dash 1, en dash 0\n{}: em dash 1, en dash 1\nem dash U+2014 count 2\nen dash U+2013 count 1\n",
        sub.join("note.md").display(),
        sub.join("deep").join("note.md").display()
    );
    assert_eq!(result.stdout, expected);
}

#[test]
fn codepoint_scan_scans_a_root_under_an_excluded_ancestor() {
    let dir = temp_dir("excluded-ancestor").join("venv").join("tree");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("note.md"), "a\u{2014}b").unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 1);
    assert!(result.stdout.contains("em dash U+2014 count 1"));
}

#[test]
fn codepoint_scan_skips_excluded_dirs_below_the_root() {
    let dir = temp_dir("excluded-dirs");
    let cache = dir.join("build");
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::write(cache.join("note.md"), "a\u{2014}b").unwrap();
    std::fs::write(dir.join("clean.md"), "clean").unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 0);
    assert!(result.stdout.contains("em dash U+2014 count 0"));
}

#[test]
fn codepoint_scan_skips_every_excluded_dir_below_the_root() {
    let dir = temp_dir("excluded-dirs-all");
    std::fs::write(dir.join("clean.md"), "clean").unwrap();
    for name in [
        ".git",
        "__pycache__",
        ".pytest_cache",
        ".venv",
        "venv",
        "node_modules",
        "build",
        "dist",
        "target",
    ] {
        let excluded = dir.join(name);
        std::fs::create_dir_all(&excluded).unwrap();
        std::fs::write(excluded.join("note.md"), "a\u{2014}b").unwrap();
    }
    let result = scan_tree(&dir);
    assert_eq!(result.status, 0, "{}", result.stdout);
    assert!(result.stdout.contains("em dash U+2014 count 0"));
    assert!(result.stdout.contains("en dash U+2013 count 0"));

    std::fs::rename(dir.join("target"), dir.join("targets")).unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 1);
    assert!(result.stdout.contains("em dash U+2014 count 1"));
}

#[test]
fn codepoint_scan_fails_loudly_on_undecodable_input() {
    let dir = temp_dir("undecodable");
    std::fs::write(dir.join("note.md"), b"\xff\xfe not utf-8").unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 2);
    assert!(result.stderr.contains("note.md"));
    assert!(result.stderr.contains("cannot decode"));
    assert!(result.stderr.contains("as UTF-8"));
}

#[test]
fn codepoint_scan_counts_a_dash_in_a_file_with_no_suffix() {
    let dir = temp_dir("no-suffix");
    std::fs::write(dir.join("LICENSE"), "a\u{2014}b").unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 1);
    assert!(result.stdout.contains("em dash U+2014 count 1"));
}

#[test]
fn codepoint_scan_counts_a_dash_in_an_uppercase_suffix_file() {
    let dir = temp_dir("upper-suffix");
    std::fs::write(dir.join("UPPER.MD"), "a\u{2014}b").unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 1);
    assert!(result.stdout.contains("em dash U+2014 count 1"));
}

#[test]
fn codepoint_scan_skips_a_file_with_an_uppercase_binary_suffix() {
    let dir = temp_dir("upper-binary");
    std::fs::write(dir.join("FAKE.PNG"), "a\u{2014}b").unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 0);
    assert!(result.stdout.contains("em dash U+2014 count 0"));
    assert!(result.stdout.contains("en dash U+2013 count 0"));
}

#[test]
fn codepoint_scan_skips_every_binary_suffix() {
    let dir = temp_dir("binary-suffixes-all");
    for suffix in [
        "png", "jpg", "jpeg", "gif", "ico", "webp", "pdf", "zip", "gz", "tar", "whl", "so",
        "dylib", "bin",
    ] {
        std::fs::write(dir.join(format!("payload.{suffix}")), "a\u{2014}b").unwrap();
    }
    let result = scan_tree(&dir);
    assert_eq!(result.status, 0, "{}", result.stdout);
    assert!(result.stdout.contains("em dash U+2014 count 0"));
    assert!(result.stdout.contains("en dash U+2013 count 0"));

    let control = temp_dir("binary-suffixes-all-control");
    std::fs::write(control.join("payload.txt"), "a\u{2014}b").unwrap();
    let result = scan_tree(&control);
    assert_eq!(result.status, 1);
    assert!(result.stdout.contains("em dash U+2014 count 1"));
}

#[cfg(unix)]
#[test]
fn codepoint_scan_passes_over_a_pipe_instead_of_reading_it() {
    let dir = temp_dir("pipe");
    std::fs::write(dir.join("clean.md"), "clean").unwrap();
    let pipe = dir.join("pipe");
    let status = Command::new("mkfifo").arg(&pipe).status().unwrap();
    assert!(status.success());
    // A scan that collected the pipe as a file would block on
    // reading it and never return, so the scan completing at
    // all is the pin, and it reports the clean file only.
    let result = scan_tree(&dir);
    assert_eq!(result.status, 0, "{}", result.stderr);
    assert!(result.stdout.contains("em dash U+2014 count 0"));
    assert!(result.stdout.contains("en dash U+2013 count 0"));
}

/// WS-A15: the scanner takes its root as a path, never as
/// text, so a root whose name is not valid Unicode scans
/// like any other. On the code this pin was written
/// against, the root was taken through std::env::args and
/// the scanner panicked on this root before scanning.
/// Guarded in WS-S1 for macOS APFS, which rejects raw non
/// UTF-8 filenames at creation with EILSEQ (WS-25).
#[cfg(unix)]
#[test]
fn codepoint_scan_takes_a_root_whose_name_is_not_unicode() {
    use std::os::unix::ffi::OsStrExt;

    let base = temp_dir("non-unicode-root");
    let root = base.join(std::ffi::OsStr::from_bytes(b"scan-\xff-root"));
    if let Err(err) = std::fs::create_dir_all(&root) {
        if non_utf8_filename_unsupported(&err) {
            return;
        }
        panic!("unexpected create_dir_all failure: {err}");
    }
    std::fs::write(root.join("clean.md"), "clean").unwrap();
    let result = scan_tree(&root);
    assert_eq!(result.status, 0, "{}", result.stderr);
    assert!(result.stdout.contains("em dash U+2014 count 0"));
    assert!(result.stdout.contains("en dash U+2013 count 0"));
    assert!(!result.stderr.contains("panicked"), "{}", result.stderr);
}

// WS-P63: the walk's coverage of a file whose own name is
// not valid Unicode stands pinned inside the tree. The
// root pin above stages the non Unicode name at the scan
// root, and this pin stages it on a file entry, the seat a
// walk that rendered each file's name as text and passed
// over the names that fail to render would skip, reporting
// zero at exit 0 where this pin requires the dash counted.
// Guarded in WS-S1 for macOS APFS, which rejects raw non
// UTF-8 filenames at creation with EILSEQ (WS-25).
#[cfg(unix)]
#[test]
fn codepoint_scan_scans_a_file_whose_name_is_not_unicode() {
    use std::os::unix::ffi::OsStrExt;

    let dir = temp_dir("non-unicode-file");
    let name = std::ffi::OsStr::from_bytes(b"bad-\xff-name.md");
    if let Err(err) = std::fs::write(dir.join(name), "a\u{2014}b") {
        if non_utf8_filename_unsupported(&err) {
            return;
        }
        panic!("unexpected write failure: {err}");
    }
    std::fs::write(dir.join("clean.md"), "clean").unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 1);
    assert!(result.stdout.contains("em dash U+2014 count 1"));
}

/// WS-A53: an argument past the root is a scan error at
/// exit 2, refused before any scan. On the code this pin
/// was written against, the scanner took its root from
/// the first argument and never examined the rest, so a
/// call naming two roots scanned the first and reported
/// its counts as if the call had named one root only.
/// Here the first root holds an em dash, so the standing
/// code exits 1 on the dash it finds.
#[test]
fn codepoint_scan_refuses_an_argument_past_the_root() {
    let dir = temp_dir("extra-argument");
    std::fs::write(dir.join("note.md"), "a\u{2014}b").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_codepoint_scan"))
        .arg(&dir)
        .arg("a-second-root")
        .output()
        .unwrap();
    assert_eq!(output.status.code().unwrap_or(-1), 2);
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(stderr.contains("scan error"), "{stderr}");
    assert!(stderr.contains("one root"), "{stderr}");
    assert!(
        output.stdout.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
}

// WS-P105: the scanner's default root stands pinned.
// The module doc names the current directory as the
// root a bare call scans, where the setup scanner this
// binary ports defaulted to the root of the repo it
// shipped in. Every other drive in this suite names
// its root, so a scanner defaulting to the executable's
// own directory, or to the tree the binary shipped in,
// passes them all whole. This pin stages a tree
// holding one em dash and no en dash and drives the
// scanner bare with its current directory set to that
// tree, so the counts answer for the staged tree alone
// or the pin fails.
#[test]
fn codepoint_scan_with_no_argument_scans_the_current_directory() {
    let dir = temp_dir("default-root");
    std::fs::write(dir.join("note.md"), "\u{2014}").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_codepoint_scan"))
        .current_dir(&dir)
        .output()
        .unwrap();
    assert_eq!(output.status.code().unwrap_or(-1), 1);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(stdout.contains("em dash U+2014 count 1"), "{stdout}");
    assert!(stdout.contains("en dash U+2013 count 0"), "{stdout}");
}

/// WS-A26: a scan whose output cannot be written is a scan
/// error at exit 2, never a panic. The pin points the
/// scanner's standard output at /dev/full, whose every write
/// fails. On the code this pin was written against, the count
/// prints panicked and the process died at exit 101. Scoped
/// to Linux in WS-S1 because /dev/full does not exist on
/// macOS, where closed-pipe pins below cover the same
/// unwritable-stream contract across Unix (WS-25).
#[cfg(target_os = "linux")]
#[test]
fn codepoint_scan_with_an_unwritable_output_is_a_scan_error() {
    use std::io::Read;

    let dir = temp_dir("full-output");
    std::fs::write(dir.join("clean.md"), "clean").unwrap();
    let full = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_codepoint_scan"))
        .arg(&dir)
        .stdout(std::process::Stdio::from(full))
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .unwrap();
    let status = child.wait().unwrap();
    assert_eq!(status.code().unwrap_or(-1), 2, "{stderr}");
    assert!(stderr.contains("scan error"), "{stderr}");
    assert!(stderr.contains("cannot write the scan output"), "{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
}

/// WS-A26, the both streams shape: with stderr also
/// redirected to /dev/full, the scan error line cannot be
/// written, and the exit code still carries the failure.
/// On the code this pin was written against, eprintln!
/// panicked on the failed stderr write and the scanner
/// exited 101. Scoped to Linux in WS-S1 alongside the
/// portable Unix closed-pipe pins below (WS-25).
#[cfg(target_os = "linux")]
#[test]
fn codepoint_scan_with_both_streams_unwritable_keeps_exit_2() {
    use std::process::Stdio;

    let root = temp_dir("scan-both-full");
    std::fs::write(root.join("a.txt"), "plain\n").unwrap();
    let out_full = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let err_full = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_codepoint_scan"))
        .arg(&root)
        .stdout(Stdio::from(out_full))
        .stderr(Stdio::from(err_full))
        .status()
        .unwrap();
    assert_eq!(status.code().unwrap_or(-1), 2);
}

/// WS-25 portable Unix unwritable-stdout pin: writing to a
/// pipe whose read end is already closed fails immediately
/// with EPIPE on both Linux and macOS, and codepoint_scan
/// reports a clean scan error at exit 2 without panicking.
#[cfg(unix)]
#[test]
fn codepoint_scan_with_a_closed_pipe_stdout_is_a_scan_error() {
    use std::io::Read;

    let dir = temp_dir("epipe-output");
    std::fs::write(dir.join("clean.md"), "clean").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_codepoint_scan"))
        .arg(&dir)
        .stdout(closed_pipe_stdio())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .unwrap();
    let status = child.wait().unwrap();
    assert_eq!(status.code().unwrap_or(-1), 2, "{stderr}");
    assert!(stderr.contains("scan error"), "{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
}

#[cfg(unix)]
#[test]
fn codepoint_scan_with_both_streams_closed_pipes_keeps_exit_2() {
    let root = temp_dir("scan-both-epipe");
    std::fs::write(root.join("a.txt"), "plain\n").unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_codepoint_scan"))
        .arg(&root)
        .stdout(closed_pipe_stdio())
        .stderr(closed_pipe_stdio())
        .status()
        .unwrap();
    assert_eq!(status.code().unwrap_or(-1), 2);
}

// The port's deliberate divergence: a scan root that does not
// stand is a scan error at exit 2, where the setup scanner this
// binary ports exited 0 with zero counts. The root here is
// never created, so the refusal names the root itself.
#[test]
fn codepoint_scan_refuses_a_root_that_does_not_stand() {
    let root = temp_dir("scan-missing-root").join("no-such-tree");
    let result = scan_tree(&root);
    assert_eq!(result.status, 2);
    assert!(result.stderr.contains("scan error"), "{}", result.stderr);
    assert!(result.stderr.contains("no-such-tree"), "{}", result.stderr);
    assert!(result.stderr.contains("cannot read"), "{}", result.stderr);
}

// WS-P85: the cannot read refusal stands pinned below the
// root as well as at it. A scanner that passed over an
// unreadable file or an unlistable directory in silence,
// counting the rest of the tree, passes every other pin
// and fails these two. Each pin probes its staging first
// and stands down where the host grants the read anyway.
#[cfg(unix)]
#[test]
fn codepoint_scan_refuses_an_unreadable_file_below_the_root() {
    use std::os::unix::fs::PermissionsExt;

    let dir = temp_dir("scan-unreadable-file");
    std::fs::write(dir.join("clean.md"), "clean").unwrap();
    let blocked = dir.join("blocked.md");
    std::fs::write(&blocked, "a\u{2014}b").unwrap();
    std::fs::set_permissions(&blocked, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&blocked).is_ok() {
        std::fs::set_permissions(&blocked, std::fs::Permissions::from_mode(0o644)).unwrap();
        return;
    }
    let result = scan_tree(&dir);
    std::fs::set_permissions(&blocked, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(result.status, 2);
    assert!(result.stderr.contains("scan error"), "{}", result.stderr);
    assert!(result.stderr.contains("cannot read"), "{}", result.stderr);
    assert!(
        result.stderr.contains(&blocked.display().to_string()),
        "{}",
        result.stderr
    );
    assert!(!result.stdout.contains("count"), "{}", result.stdout);
}

#[cfg(unix)]
#[test]
fn codepoint_scan_refuses_an_unlistable_directory_below_the_root() {
    use std::os::unix::fs::PermissionsExt;

    let dir = temp_dir("scan-unlistable-dir");
    std::fs::write(dir.join("clean.md"), "clean").unwrap();
    let sub = dir.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join("inner.md"), "a\u{2014}b").unwrap();
    std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read_dir(&sub).is_ok() {
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o755)).unwrap();
        return;
    }
    let result = scan_tree(&dir);
    std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(result.status, 2);
    assert!(result.stderr.contains("scan error"), "{}", result.stderr);
    assert!(result.stderr.contains("cannot read"), "{}", result.stderr);
    assert!(
        result.stderr.contains(&sub.display().to_string()),
        "{}",
        result.stderr
    );
    assert!(!result.stdout.contains("count"), "{}", result.stdout);
}

/// WS-A73: a symlink to a directory below the scan root is
/// passed over, never followed. The link names a directory
/// outside the root holding a dash file. A walk that
/// classified by followed metadata would descend through
/// the link and count that dash, and on a cyclic link would
/// recurse without bound. The standing collect rule takes
/// an entry only when it is a regular file or a link to
/// one, so the scan stays inside the root it was given.
#[cfg(unix)]
#[test]
fn codepoint_scan_does_not_follow_a_symlink_to_a_directory() {
    let base = temp_dir("linked-dir");
    let outside = base.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("note.md"), "a\u{2014}b").unwrap();
    let root = base.join("root");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("clean.md"), "clean").unwrap();
    std::os::unix::fs::symlink(&outside, root.join("linked")).unwrap();
    let result = scan_tree(&root);
    assert_eq!(result.status, 0, "{}", result.stderr);
    assert!(result.stdout.contains("em dash U+2014 count 0"));
    assert!(result.stdout.contains("en dash U+2013 count 0"));
}

/// WS-A73: a symlink to a regular file is scanned through,
/// the module doc's link clause standing on this pin alone.
/// The link inside the root names a dash file outside it. A
/// collect rule that dropped the symlink arm would skip the
/// link silently and report zero counts at exit 0, so a
/// dash standing behind a link would pass the gate unseen.
#[cfg(unix)]
#[test]
fn codepoint_scan_scans_through_a_symlink_to_a_file() {
    let base = temp_dir("linked-file");
    let target = base.join("outside.md");
    std::fs::write(&target, "a\u{2014}b").unwrap();
    let root = base.join("root");
    std::fs::create_dir_all(&root).unwrap();
    std::os::unix::fs::symlink(&target, root.join("linked.md")).unwrap();
    let result = scan_tree(&root);
    assert_eq!(result.status, 1);
    assert!(result.stdout.contains("em dash U+2014 count 1"));
    assert!(result.stdout.contains("linked.md"));
}
