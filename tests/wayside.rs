//! The behaviour pins, translated pin for pin from the Python
//! suite that closed Round 1. Each translated test names the
//! same fact its Python original named, and the parametrized
//! families expand to one test per value, named by the value.
//! The translation stood at parity with the Python suite when
//! the port landed, at 76 translated tests. Pins added since
//! the port, by the port's own repair pass and by the audit
//! programme, stand beside the translated family and carry
//! their finding numbers where they land, so the file's test
//! count is no longer the translated count. Where the Rust
//! harness
//! cannot carry a Python mechanism, the pin keeps its substance
//! and changes its injection, and each such change is stated
//! where it lands. The monkeypatched directory listing of the
//! two walk error pins is the listing seam on the library's
//! state tree reader. The parallel writers pin spawns this test
//! binary in a worker mode, so the writers are separate
//! processes racing the store lock, as the Python driver
//! processes were. The killed writer pin drives the built
//! wayside binary, as the plan for the port records.
//!
//! Reported separately from the translated count, in the
//! fixture module at the bottom: one test per Python written
//! fixture store, and one manifest byte identity pin.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use wayside::{
    checkpoint, checkpoint_with_ingestion, checkpoint_with_reader, fork, list_checkpoints, restore,
    restore_with_options, rewind, rewind_with_options, show, Error, IngestSources, RestoreOptions,
    StateTreeReader,
};
mod common;

use common::{
    checkpoint_dir, copy_tree, damage_manifest_json, damage_manifest_text, expect_error,
    fixture_root, hash_tree, make_state, manifest_path, run_cli, sha256_hex, tree_bytes, CliOutput,
    EMPTY_SHA256,
};

fn temp_dir(tag: &str) -> PathBuf {
    common::temp_dir("wayside-test", tag)
}

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn env_of(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

/// Drive the CLI with a deadline, for the pin whose Python
/// shape fails the test when the command hangs.
fn run_cli_timed(store: &Path, args: &[&str], timeout: Duration) -> CliOutput {
    let mut child = Command::new(env!("CARGO_BIN_EXE_wayside"))
        .arg("--store")
        .arg(store)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            child
                .stdout
                .take()
                .unwrap()
                .read_to_end(&mut stdout)
                .unwrap();
            child
                .stderr
                .take()
                .unwrap()
                .read_to_end(&mut stderr)
                .unwrap();
            return CliOutput {
                status: status.code().unwrap_or(-1),
                stdout: String::from_utf8_lossy(&stdout).into_owned(),
                stderr: String::from_utf8_lossy(&stderr).into_owned(),
            };
        }
        if started.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the command did not finish, it hung");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn checkpoint_records_files_env_and_memory() {
    let base = temp_dir("records");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[
            ("notes.txt", b"synthetic notes"),
            ("work/plan.txt", b"synthetic plan"),
        ],
    );
    let env = env_of(&[("MODE", "synthetic"), ("LEVEL", "3")]);
    let manifest = checkpoint(
        &store,
        "alpha",
        &state,
        Some(&env),
        b"synthetic memory document",
    )
    .unwrap();
    assert_eq!(manifest.format, "wayside-checkpoint/1");
    assert_eq!(manifest.session, "alpha");
    assert_eq!(manifest.sequence, 1);
    assert_eq!(
        manifest.env,
        env_of(&[("LEVEL", "3"), ("MODE", "synthetic")])
    );
    let paths: Vec<&str> = manifest
        .files
        .iter()
        .map(|entry| entry.path.as_str())
        .collect();
    assert_eq!(paths, ["notes.txt", "work/plan.txt"]);
    for entry in &manifest.files {
        let payload = checkpoint_dir(&store, "alpha", 1)
            .join("files")
            .join(&entry.path);
        let bytes = std::fs::read(&payload).unwrap();
        assert_eq!(bytes, std::fs::read(state.join(&entry.path)).unwrap());
        assert_eq!(entry.size, bytes.len() as i128);
        assert_eq!(entry.sha256, sha256_hex(&bytes));
    }
    assert_eq!(
        manifest.memory.size,
        b"synthetic memory document".len() as i128
    );
    assert_eq!(show(&store, "alpha", 1).unwrap(), manifest);
    let listed: Vec<i64> = list_checkpoints(&store, "alpha")
        .unwrap()
        .iter()
        .map(|entry| entry.sequence)
        .collect();
    assert_eq!(listed, [1]);
}

#[test]
fn checkpoint_never_records_the_live_environment() {
    let _guard = ENV_LOCK.lock().unwrap();
    std::env::set_var("WAYSIDE_UNDECLARED_PROBE", "synthetic-undeclared-value");
    let base = temp_dir("live-env");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let env = env_of(&[("DECLARED", "yes")]);
    let manifest = checkpoint(&store, "alpha", &state, Some(&env), b"").unwrap();
    std::env::remove_var("WAYSIDE_UNDECLARED_PROBE");
    assert_eq!(manifest.env, env_of(&[("DECLARED", "yes")]));
    let raw = std::fs::read_to_string(manifest_path(&store, "alpha", 1)).unwrap();
    assert!(!raw.contains("WAYSIDE_UNDECLARED_PROBE"));
    assert!(!raw.contains("synthetic-undeclared-value"));
}

#[test]
fn checkpoint_refuses_a_missing_state_directory() {
    let base = temp_dir("missing-state");
    let error = expect_error(checkpoint(
        &base.join("store"),
        "alpha",
        &base.join("nope"),
        None,
        b"",
    ));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert_eq!(
        error.to_string(),
        format!(
            "the state directory at {} does not exist or is not a directory",
            base.join("nope").display()
        )
    );
}

#[test]
fn checkpoint_refuses_when_the_session_position_is_a_regular_file() {
    // WS-P71: the checkpoint creation refusal's store sentence
    // stands pinned at its own seat. A regular file standing at
    // the session's own position passes the link check and the
    // state walk, and the creation of the session's checkpoints
    // directory is the first seat that can refuse.
    let base = temp_dir("session-position-file");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    std::fs::create_dir_all(store.join("sessions")).unwrap();
    std::fs::write(store.join("sessions").join("alpha"), b"planted").unwrap();
    let error = expect_error(checkpoint(&store, "alpha", &state, None, b""));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error.to_string().contains(&format!(
            "the store at {} cannot be written",
            store.display()
        )),
        "{error}"
    );
}

#[test]
fn checkpoint_refuses_when_the_store_path_is_a_regular_file() {
    // WS-P72: the store lock's opened refusal stands pinned at
    // its own seat. The store path itself standing as a regular
    // file passes checkpoint's validations and the state walk,
    // and the lock's creation of the store root is the first
    // seat that touches the store.
    let base = temp_dir("store-path-file");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    std::fs::write(&store, b"planted").unwrap();
    let error = expect_error(checkpoint(&store, "alpha", &state, None, b""));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error.to_string().contains(&format!(
            "the store at {} cannot be opened",
            store.display()
        )),
        "{error}"
    );
}

// Scoped to Unix in WS-S1 because the test stages Unix symlinks
// via std::os::unix::fs::symlink (WS-25).
#[cfg(unix)]
#[test]
fn checkpoint_refuses_a_symlink_in_the_state_tree() {
    let base = temp_dir("state-link");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("real.txt", b"real")]);
    std::os::unix::fs::symlink(state.join("real.txt"), state.join("link.txt")).unwrap();
    let error = expect_error(checkpoint(&store, "alpha", &state, None, b""));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error
            .message()
            .contains("the state directory holds a symbolic link at"),
        "{}",
        error.message()
    );
    assert!(
        error
            .message()
            .contains("which a checkpoint does not record"),
        "{}",
        error.message()
    );
    std::fs::remove_file(state.join("link.txt")).unwrap();
    std::os::unix::fs::symlink(&state, state.join("linked-dir")).unwrap();
    let error = expect_error(checkpoint(&store, "alpha", &state, None, b""));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error
            .message()
            .contains("the state directory holds a symbolic link at"),
        "{}",
        error.message()
    );
    assert!(
        error
            .message()
            .contains("which a checkpoint does not record"),
        "{}",
        error.message()
    );
}

#[cfg(unix)]
#[test]
fn checkpoint_refuses_a_dangling_symlink_in_the_state_tree() {
    // WS-P96: the walk classifies a link by the metadata that
    // follows it, and a link whose target does not stand fails
    // that followed read, the failure folding to false so the
    // entry lands in the files list carrying its link fact and
    // the link refusal answers. Every standing link staging
    // names a target that stands, so the fold seat stood
    // exercised by no pin.
    let base = temp_dir("state-dangling-link");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("real.txt", b"real")]);
    std::os::unix::fs::symlink(state.join("missing.txt"), state.join("dangling.txt")).unwrap();
    let error = expect_error(checkpoint(&store, "alpha", &state, None, b""));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error
            .message()
            .contains("the state directory holds a symbolic link at"),
        "{}",
        error.message()
    );
    assert!(
        error
            .message()
            .contains("which a checkpoint does not record"),
        "{}",
        error.message()
    );
}

// Scoped to Unix in WS-S1 because the test stages a POSIX FIFO
// via libc::mkfifo (WS-25).
#[cfg(unix)]
#[test]
fn checkpoint_refuses_a_non_regular_file_in_the_state_tree() {
    let base = temp_dir("state-fifo");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("real.txt", b"real")]);
    let fifo = state.join("pipe");
    let c_path = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
    let made = unsafe { libc::mkfifo(c_path.as_ptr(), 0o644) };
    assert_eq!(made, 0);
    let error = expect_error(checkpoint(&store, "alpha", &state, None, b""));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error
            .message()
            .contains("the state directory holds a non regular file at"),
        "{}",
        error.message()
    );
    assert!(
        error
            .message()
            .contains("which a checkpoint does not record"),
        "{}",
        error.message()
    );
}

#[test]
fn checkpoint_refuses_a_reserved_top_level_name() {
    let base = temp_dir("reserved");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("wayside.env", b"planted")]);
    let error = expect_error(checkpoint(&store, "alpha", &state, None, b""));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error
            .message()
            .contains("the state directory holds a top level file named wayside.env"),
        "{}",
        error.message()
    );
    assert!(
        error
            .message()
            .contains("which is a name restore writes, so a checkpoint does not record it"),
        "{}",
        error.message()
    );
    let state2 = make_state(
        &base.join("state2"),
        &[("nested/wayside.env", b"nested is fine")],
    );
    let manifest = checkpoint(&store, "alpha", &state2, None, b"").unwrap();
    let paths: Vec<&str> = manifest
        .files
        .iter()
        .map(|entry| entry.path.as_str())
        .collect();
    assert_eq!(paths, ["nested/wayside.env"]);
}

#[test]
fn checkpoint_of_an_empty_state_tree_records_no_files() {
    let base = temp_dir("empty-tree");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[]);
    let manifest = checkpoint(&store, "alpha", &state, None, b"").unwrap();
    assert!(manifest.files.is_empty());
    let target = base.join("target");
    restore(&store, "alpha", 1, &target).unwrap();
    let mut names: Vec<String> = std::fs::read_dir(&target)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["wayside.env", "wayside.memory"]);
}

#[test]
fn memory_defaults_to_an_empty_document() {
    let base = temp_dir("memory-default");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let manifest = checkpoint(&store, "alpha", &state, None, b"").unwrap();
    assert_eq!(manifest.memory.sha256, EMPTY_SHA256);
    assert_eq!(manifest.memory.size, 0);
    let target = base.join("target");
    restore(&store, "alpha", 1, &target).unwrap();
    assert_eq!(std::fs::read(target.join("wayside.memory")).unwrap(), b"");
}

#[test]
fn env_values_with_a_newline_or_nul_are_refused() {
    let base = temp_dir("env-refused");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    for (env, sentence) in [
        (
            env_of(&[("BAD", "two\nlines")]),
            "invalid env, the env value for BAD is not a single line of text",
        ),
        (
            env_of(&[("BAD", "has\0nul")]),
            "invalid env, the env value for BAD is not a single line of text",
        ),
        (
            env_of(&[("1BAD", "fine value")]),
            "invalid env, the env key '1BAD' is not a sound env name",
        ),
    ] {
        let error = expect_error(checkpoint(&store, "alpha", &state, Some(&env), b""));
        assert!(matches!(error, Error::Wayside(_)), "{error:?}");
        assert_eq!(error.to_string(), sentence);
    }
}

#[test]
fn sequences_increment_and_list_in_order() {
    let base = temp_dir("sequence-order");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    for expected in [1, 2, 3] {
        let manifest = checkpoint(&store, "alpha", &state, None, b"").unwrap();
        assert_eq!(manifest.sequence, expected);
    }
    let listed: Vec<i64> = list_checkpoints(&store, "alpha")
        .unwrap()
        .iter()
        .map(|entry| entry.sequence)
        .collect();
    assert_eq!(listed, [1, 2, 3]);
}

#[test]
fn restore_materializes_exactly() {
    let base = temp_dir("restore-exact");
    let store = base.join("store");
    let binary: Vec<u8> = (0..=255u8).collect();
    let state = make_state(
        &base.join("state"),
        &[("top.txt", b"top bytes"), ("deep/nested/file.bin", &binary)],
    );
    let env = env_of(&[("ZED", "last"), ("FIRST", "1")]);
    checkpoint(&store, "alpha", &state, Some(&env), b"memory payload").unwrap();
    let target = base.join("target");
    restore(&store, "alpha", 1, &target).unwrap();
    assert_eq!(std::fs::read(target.join("top.txt")).unwrap(), b"top bytes");
    assert_eq!(
        std::fs::read(target.join("deep/nested/file.bin")).unwrap(),
        binary
    );
    assert_eq!(
        std::fs::read(target.join("wayside.memory")).unwrap(),
        b"memory payload"
    );
    let env_text = std::fs::read_to_string(target.join("wayside.env")).unwrap();
    let lines: Vec<&str> = env_text.lines().collect();
    assert!(lines[0].starts_with('#'));
    assert_eq!(lines[1..], ["FIRST=1", "ZED=last"]);
}

#[test]
fn restore_into_an_empty_existing_directory() {
    let base = temp_dir("restore-empty-dir");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let target = base.join("target");
    std::fs::create_dir_all(&target).unwrap();
    restore(&store, "alpha", 1, &target).unwrap();
    assert_eq!(std::fs::read(target.join("a.txt")).unwrap(), b"a");
}

#[test]
fn restore_refuses_a_non_empty_target_and_leaves_it_untouched() {
    let base = temp_dir("restore-nonempty");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let target = base.join("target");
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("sentinel.txt"), b"do not touch").unwrap();
    let error = expect_error(restore(&store, "alpha", 1, &target));
    assert!(matches!(error, Error::Target(_)), "{error:?}");
    assert_eq!(
        error.to_string(),
        format!(
            "the restore target at {} is not empty, and restore never overwrites a non empty directory",
            target.display()
        )
    );
    let mut expected = BTreeMap::new();
    expected.insert("sentinel.txt".to_string(), sha256_hex(b"do not touch"));
    assert_eq!(hash_tree(&target), expected);
}

/// WS-A2: a populated target whose listing fails is refused
/// before a byte is placed. The shape is the one the Round 2
/// probe ran against the frozen implementation: the target
/// stands at mode 300, write and execute without read, so
/// placement would succeed if it were attempted, and the
/// restore runs as user nobody when the suite runs as root,
/// so the permission bits bind the listing. On the code this
/// pin was written against, the failed listing was skipped
/// and the restore placed the checkpoint beside the sentinel.
#[cfg(unix)]
#[test]
fn restore_refuses_a_populated_target_it_cannot_list() {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::process::CommandExt;

    let base = temp_dir("restore-unlistable");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    // The restore reads the store as the unprivileged user,
    // so open the staged tree up explicitly, whatever the
    // umask the suite runs under, and let that user open the
    // store lock for writing.
    let as_root = unsafe { libc::getuid() } == 0;
    let mut stack = vec![base.clone()];
    while let Some(dir) = stack.pop() {
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path
                .file_name()
                .is_some_and(|name| name.to_string_lossy() == "wayside.lock")
            {
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666)).unwrap();
            } else {
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
            }
        }
    }
    let target = base.join("target");
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("sentinel.txt"), b"do not touch").unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o300)).unwrap();
    if as_root {
        let c_target = std::ffi::CString::new(target.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::chown(c_target.as_ptr(), 65534, 65534) }, 0);
    }
    let mut command = Command::new(env!("CARGO_BIN_EXE_wayside"));
    command
        .arg("--store")
        .arg(&store)
        .arg("restore")
        .arg("--target")
        .arg(&target)
        .arg("alpha")
        .arg("1");
    if as_root {
        command.uid(65534).gid(65534);
    }
    let output = command.output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(output.status.code().unwrap_or(-1), 2, "{stderr}");
    assert!(stderr.contains("cannot be listed"), "{stderr}");
    // Open the listing back up so the staged tree can be read
    // and cleaned up, then prove nothing was placed.
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut expected = BTreeMap::new();
    expected.insert("sentinel.txt".to_string(), sha256_hex(b"do not touch"));
    assert_eq!(hash_tree(&target), expected);
}

#[test]
fn restore_refuses_a_file_at_the_target_path() {
    let base = temp_dir("restore-file-target");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let target = base.join("target");
    std::fs::write(&target, b"a file, not a directory").unwrap();
    let error = expect_error(restore(&store, "alpha", 1, &target));
    assert!(matches!(error, Error::Target(_)), "{error:?}");
    assert_eq!(
        error.to_string(),
        format!(
            "the restore target at {} exists and is not a directory",
            target.display()
        )
    );
    assert_eq!(std::fs::read(&target).unwrap(), b"a file, not a directory");
}

#[test]
fn flipped_payload_byte_fails_restore_and_places_nothing() {
    let base = temp_dir("flipped-payload");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"original bytes")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let payload = checkpoint_dir(&store, "alpha", 1)
        .join("files")
        .join("a.txt");
    let mut damaged = std::fs::read(&payload).unwrap();
    damaged[0] ^= 0xff;
    std::fs::write(&payload, &damaged).unwrap();
    let target = base.join("target");
    let error = expect_error(restore(&store, "alpha", 1, &target));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error
            .message()
            .contains("the payload for a.txt does not match its recorded hash and size"),
        "{}",
        error.message()
    );
    assert!(!target.exists());
}

#[test]
fn flipped_memory_byte_fails_restore_and_places_nothing() {
    let base = temp_dir("flipped-memory");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"memory bytes").unwrap();
    let memory = checkpoint_dir(&store, "alpha", 1).join("memory.bin");
    let mut damaged = std::fs::read(&memory).unwrap();
    let last = damaged.len() - 1;
    damaged[last] ^= 0xff;
    std::fs::write(&memory, &damaged).unwrap();
    let target = base.join("target");
    let error = expect_error(restore(&store, "alpha", 1, &target));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error
            .message()
            .contains("the memory document does not match its recorded hash and size"),
        "{}",
        error.message()
    );
    assert!(!target.exists());
}

// WS-A55: the payload reading family's presence arms. A recorded
// payload removed from a written checkpoint draws the missing
// tail of the corrupt checkpoint refusal, through restore and
// through verify alike, and nothing is placed. The family's
// mismatch arms stand pinned by the flipped byte pins above.

#[test]
fn missing_payload_fails_restore_and_verify_and_places_nothing() {
    let base = temp_dir("missing-payload");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"original bytes")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    std::fs::remove_file(
        checkpoint_dir(&store, "alpha", 1)
            .join("files")
            .join("a.txt"),
    )
    .unwrap();
    let target = base.join("target");
    let error = expect_error(restore(&store, "alpha", 1, &target));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error.message().contains("the payload for a.txt is missing"),
        "{}",
        error.message()
    );
    assert!(!target.exists());
    let error = expect_error(wayside::verify_checkpoint(&store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error.message().contains("the payload for a.txt is missing"),
        "{}",
        error.message()
    );
}

#[test]
fn missing_memory_document_fails_restore_and_places_nothing() {
    let base = temp_dir("missing-memory");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"memory bytes").unwrap();
    std::fs::remove_file(checkpoint_dir(&store, "alpha", 1).join("memory.bin")).unwrap();
    let target = base.join("target");
    let error = expect_error(restore(&store, "alpha", 1, &target));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error.message().contains("the memory document is missing"),
        "{}",
        error.message()
    );
    assert!(!target.exists());
}

#[test]
fn a_checkpoint_never_changes_once_written() {
    let base = temp_dir("immutable");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"first")]);
    checkpoint(&store, "alpha", &state, None, b"one").unwrap();
    let before = hash_tree(&checkpoint_dir(&store, "alpha", 1));
    std::fs::write(state.join("a.txt"), b"second").unwrap();
    checkpoint(&store, "alpha", &state, None, b"two").unwrap();
    checkpoint(&store, "alpha", &state, None, b"three").unwrap();
    assert_eq!(hash_tree(&checkpoint_dir(&store, "alpha", 1)), before);
}

// WS-A60: the payload reading family's presence refusal. An entry
// standing at a recorded payload's path that is not a regular file
// draws the compound tail, missing or not a regular file, through
// restore and through verify alike, and nothing is placed. The
// removed case stands pinned by WS-A55's pins in their own seat.

#[test]
fn directory_at_payload_path_fails_restore_and_verify_and_places_nothing() {
    let base = temp_dir("directory-payload");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"original bytes")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let payload = checkpoint_dir(&store, "alpha", 1)
        .join("files")
        .join("a.txt");
    std::fs::remove_file(&payload).unwrap();
    std::fs::create_dir(&payload).unwrap();
    let target = base.join("target");
    let error = expect_error(restore(&store, "alpha", 1, &target));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error
            .message()
            .contains("the payload for a.txt is missing or is not a regular file"),
        "{}",
        error.message()
    );
    assert!(!target.exists());
    let error = expect_error(wayside::verify_checkpoint(&store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error
            .message()
            .contains("the payload for a.txt is missing or is not a regular file"),
        "{}",
        error.message()
    );
}

#[test]
fn directory_at_memory_path_fails_restore_and_places_nothing() {
    let base = temp_dir("directory-memory");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"memory bytes").unwrap();
    let memory = checkpoint_dir(&store, "alpha", 1).join("memory.bin");
    std::fs::remove_file(&memory).unwrap();
    std::fs::create_dir(&memory).unwrap();
    let target = base.join("target");
    let error = expect_error(restore(&store, "alpha", 1, &target));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error
            .message()
            .contains("the memory document is missing or is not a regular file"),
        "{}",
        error.message()
    );
    assert!(!target.exists());
}

#[test]
fn manifest_with_a_duplicate_top_level_key_is_refused() {
    let base = temp_dir("dup-top");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    damage_manifest_text(&store, "alpha", 1, &|text| {
        text.replacen(
            "\"format\": \"wayside-checkpoint/1\",",
            "\"format\": \"wayside-checkpoint/1\",\n  \"format\": \"wayside-checkpoint/1\",",
            1,
        )
    });
    let error = expect_error(show(&store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
}

#[test]
fn manifest_with_a_duplicate_nested_key_is_refused() {
    let base = temp_dir("dup-nested");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    damage_manifest_text(&store, "alpha", 1, &|text| {
        text.replacen(
            "\"path\": \"a.txt\",",
            "\"path\": \"a.txt\",\n      \"path\": \"a.txt\",",
            1,
        )
    });
    let error = expect_error(restore(&store, "alpha", 1, &base.join("target")));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
}

#[test]
fn manifest_with_a_duplicate_key_carrying_the_separator_is_refused() {
    let base = temp_dir("dup-separator");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let env = env_of(&[("MODE", "first")]);
    checkpoint(&store, "alpha", &state, Some(&env), b"").unwrap();
    damage_manifest_text(&store, "alpha", 1, &|text| {
        text.replacen(
            "\"MODE\": \"first\"",
            "\"note at line 5\": \"first\",\n    \"note at line 5\": \"second\"",
            1,
        )
    });
    let error = expect_error(show(&store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error
            .message()
            .contains("it repeats the key note at line 5"),
        "{}",
        error.message()
    );
}

#[test]
fn manifest_with_a_wrong_format_is_refused() {
    let base = temp_dir("wrong-format");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    damage_manifest_text(&store, "alpha", 1, &|text| {
        text.replace("wayside-checkpoint/1", "wayside-checkpoint/2")
    });
    let error = expect_error(show(&store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
}

#[test]
fn manifest_with_an_array_top_level_is_refused() {
    let base = temp_dir("top-array");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    damage_manifest_text(&store, "alpha", 1, &|_text| "[]".to_string());
    let error = expect_error(show(&store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error.message().contains("the top level is not an object"),
        "{}",
        error.message()
    );
}

/// WS-A35: the files list order judgement refuses a manifest
/// whose file entries stand out of path order. The pin guards
/// the judgement the adjacent pair repair must not move: it
/// passes on the clone and sort form the repair replaces and
/// on the repaired form, and fails on a repair that weakens
/// the judgement, a non strict comparison among them.
#[test]
fn manifest_with_file_entries_out_of_order_is_refused() {
    let base = temp_dir("files-order");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a"), ("b.txt", b"b")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["files"].as_array_mut().unwrap().swap(0, 1);
    });
    let error = expect_error(show(&store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error
            .message()
            .contains("the file entries are not in path order or repeat a path"),
        "{}",
        error.message()
    );
}

/// WS-A35: the same judgement refuses a manifest whose files
/// list repeats an entry, the uniqueness half of the one
/// judgement, guarded the same way.
#[test]
fn manifest_with_a_repeated_file_entry_is_refused() {
    let base = temp_dir("files-repeat");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    damage_manifest_json(&store, "alpha", 1, &|value| {
        let entry = value["files"][0].clone();
        value["files"].as_array_mut().unwrap().push(entry);
    });
    let error = expect_error(show(&store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error
            .message()
            .contains("the file entries are not in path order or repeat a path"),
        "{}",
        error.message()
    );
}

#[test]
fn manifest_with_a_missing_or_extra_field_is_refused() {
    let base = temp_dir("field-set");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value.as_object_mut().unwrap().remove("env");
    });
    let error = expect_error(show(&store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    checkpoint(&store, "beta", &state, None, b"").unwrap();
    damage_manifest_json(&store, "beta", 1, &|value| {
        value
            .as_object_mut()
            .unwrap()
            .insert("surprise".to_string(), serde_json::json!(1));
    });
    let error = expect_error(show(&store, "beta", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
}

#[test]
fn manifest_with_undecodable_bytes_is_refused() {
    let base = temp_dir("undecodable");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    std::fs::write(
        manifest_path(&store, "alpha", 1),
        b"\xff\xfe not a manifest",
    )
    .unwrap();
    let error = expect_error(show(&store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
}

#[test]
fn manifest_naming_a_foreign_session_or_sequence_is_refused() {
    let base = temp_dir("foreign-names");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["session"] = serde_json::json!("other");
    });
    let error = expect_error(show(&store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    checkpoint(&store, "beta", &state, None, b"").unwrap();
    damage_manifest_json(&store, "beta", 1, &|value| {
        value["sequence"] = serde_json::json!(99);
    });
    let error = expect_error(show(&store, "beta", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
}

fn unsafe_recorded_path_case(tag: &str, bad_path: &str) {
    let base = temp_dir(tag);
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["files"][0]["path"] = serde_json::json!(bad_path);
    });
    let error = expect_error(show(&store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    let target = base.join("target");
    let error = expect_error(restore(&store, "alpha", 1, &target));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(!target.exists());
    assert!(!base.join("escape.txt").exists());
}

#[test]
fn manifest_with_an_unsafe_recorded_path_is_refused_parent_reference() {
    unsafe_recorded_path_case("unsafe-parent", "../escape.txt");
}

#[test]
fn manifest_with_an_unsafe_recorded_path_is_refused_absolute_path() {
    unsafe_recorded_path_case("unsafe-absolute", "/etc/passwd");
}

#[test]
fn manifest_with_an_unsafe_recorded_path_is_refused_nested_parent_reference() {
    unsafe_recorded_path_case("unsafe-nested-parent", "a/../../escape.txt");
}

#[test]
fn manifest_with_an_unsafe_recorded_path_is_refused_backslash() {
    unsafe_recorded_path_case("unsafe-backslash", "a\\b.txt");
}

fn unsafe_session_id_case(tag: &str, bad_id: &str) {
    let base = temp_dir(tag);
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let error = expect_error(checkpoint(&store, bad_id, &state, None, b""));
    assert!(matches!(error, Error::InvalidName(_)), "{error:?}");
    let error = expect_error(list_checkpoints(&store, bad_id));
    assert!(matches!(error, Error::InvalidName(_)), "{error:?}");
}

#[test]
fn unsafe_session_ids_are_refused_parent_reference() {
    unsafe_session_id_case("bad-id-parent", "../x");
}

#[test]
fn unsafe_session_ids_are_refused_slash() {
    unsafe_session_id_case("bad-id-slash", "a/b");
}

#[test]
fn unsafe_session_ids_are_refused_backslash() {
    unsafe_session_id_case("bad-id-backslash", "a\\b");
}

#[test]
fn unsafe_session_ids_are_refused_empty() {
    unsafe_session_id_case("bad-id-empty", "");
}

#[test]
fn unsafe_session_ids_are_refused_upper() {
    unsafe_session_id_case("bad-id-upper", "UPPER");
}

#[test]
fn unsafe_session_ids_are_refused_lead_hyphen() {
    unsafe_session_id_case("bad-id-lead", "-lead");
}

#[test]
fn unsafe_session_ids_are_refused_space() {
    unsafe_session_id_case("bad-id-space", "a b");
}

#[test]
fn unsafe_session_ids_are_refused_double_dot() {
    unsafe_session_id_case("bad-id-dots", "a..b");
}

#[test]
fn unsafe_session_ids_are_refused_too_long() {
    unsafe_session_id_case("bad-id-long", &"x".repeat(65));
}

#[test]
fn list_and_show_on_a_missing_session_are_clean_errors() {
    let base = temp_dir("missing-session");
    let store = base.join("store");
    let error = expect_error(list_checkpoints(&store, "ghost"));
    assert!(matches!(error, Error::NotFound(_)), "{error:?}");
    let error = expect_error(show(&store, "ghost", 1));
    assert!(matches!(error, Error::NotFound(_)), "{error:?}");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let error = expect_error(show(&store, "alpha", 7));
    assert!(matches!(error, Error::NotFound(_)), "{error:?}");
}

#[test]
fn planted_residue_is_ignored_by_list_and_sequence() {
    let base = temp_dir("residue");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let residue = store
        .join("sessions")
        .join("alpha")
        .join("checkpoints")
        .join(".tmp-deadbeef");
    std::fs::create_dir_all(&residue).unwrap();
    std::fs::write(residue.join("manifest.json"), "{}").unwrap();
    let listed: Vec<i64> = list_checkpoints(&store, "alpha")
        .unwrap()
        .iter()
        .map(|entry| entry.sequence)
        .collect();
    assert_eq!(listed, [1]);
    let manifest = checkpoint(&store, "alpha", &state, None, b"").unwrap();
    assert_eq!(manifest.sequence, 2);
    let ghost = store
        .join("sessions")
        .join("ghost")
        .join("checkpoints")
        .join(".tmp-cafe");
    std::fs::create_dir_all(&ghost).unwrap();
    std::fs::write(ghost.join("manifest.json"), "{}").unwrap();
    assert_eq!(list_checkpoints(&store, "ghost").unwrap(), []);
}

#[test]
fn planted_non_canonical_sequence_directory_is_ignored() {
    let base = temp_dir("non-canonical");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    // An alias spelling of sequence 1: a full copy of the real
    // checkpoint directory under a name with an extra zero.
    copy_tree(
        &checkpoint_dir(&store, "alpha", 1),
        &store
            .join("sessions")
            .join("alpha")
            .join("checkpoints")
            .join("0000001"),
    );
    // An alias spelling of a higher value whose canonical
    // directory does not stand at all.
    std::fs::create_dir_all(
        store
            .join("sessions")
            .join("alpha")
            .join("checkpoints")
            .join("0000007"),
    )
    .unwrap();
    let listed: Vec<i64> = list_checkpoints(&store, "alpha")
        .unwrap()
        .iter()
        .map(|entry| entry.sequence)
        .collect();
    assert_eq!(listed, [1]);
    assert_eq!(show(&store, "alpha", 1).unwrap().sequence, 1);
    let manifest = checkpoint(&store, "alpha", &state, None, b"").unwrap();
    assert_eq!(manifest.sequence, 2);
}

/// WS-A56: a planted sequence directory naming zero counts
/// nowhere. Sequence numbers start at 1, so the canonical
/// spelling of zero, 000000, names no published checkpoint,
/// exactly as an alias spelling names none: the listing
/// passes it over, sequence assignment is unaffected by it,
/// and a session holding only an empty zero directory holds
/// no checkpoint for fork's refusal. On the code this pin
/// was written against, the planted zero stood first in the
/// listing and the fork into the zero only session was
/// refused as already holding a checkpoint.
#[test]
fn planted_zero_sequence_directory_is_ignored() {
    let base = temp_dir("zero-sequence");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    // A complete planted checkpoint at sequence 0: a full
    // copy of the real checkpoint under the canonical name
    // of zero, its manifest naming sequence 0.
    copy_tree(
        &checkpoint_dir(&store, "alpha", 1),
        &store
            .join("sessions")
            .join("alpha")
            .join("checkpoints")
            .join("000000"),
    );
    damage_manifest_json(&store, "alpha", 0, &|value| {
        value["sequence"] = serde_json::json!(0);
    });
    let listed: Vec<i64> = list_checkpoints(&store, "alpha")
        .unwrap()
        .iter()
        .map(|entry| entry.sequence)
        .collect();
    assert_eq!(listed, [1]);
    let manifest = checkpoint(&store, "alpha", &state, None, b"").unwrap();
    assert_eq!(manifest.sequence, 2);
    // A session holding only a complete zero checkpoint
    // lists nothing: the enumeration the listing and the
    // allocator share excludes zero outright, not merely
    // beside a real checkpoint.
    copy_tree(
        &checkpoint_dir(&store, "alpha", 1),
        &store
            .join("sessions")
            .join("zeroonly")
            .join("checkpoints")
            .join("000000"),
    );
    damage_manifest_json(&store, "zeroonly", 0, &|value| {
        value["sequence"] = serde_json::json!(0);
    });
    assert!(list_checkpoints(&store, "zeroonly").unwrap().is_empty());
    // A session holding only an empty zero directory holds
    // no checkpoint, so fork into it proceeds.
    let ghost = store
        .join("sessions")
        .join("ghost")
        .join("checkpoints")
        .join("000000");
    std::fs::create_dir_all(&ghost).unwrap();
    let forked = fork(&store, "alpha", 1, "ghost").unwrap();
    assert_eq!(forked.session, "ghost");
    assert_eq!(forked.sequence, 1);
}

/// The worker mode of the parallel writers pin. Spawned by
/// the pin below as a separate process with the
/// WAYSIDE_WORKER_ variables set, and run by the suite without
/// them it returns at once and asserts nothing. As a worker,
/// a failed checkpoint fails the test and the worker process
/// exits nonzero, which the pin asserts against.
#[test]
fn parallel_worker_entry() {
    let Ok(store) = std::env::var("WAYSIDE_WORKER_STORE") else {
        return;
    };
    let session = std::env::var("WAYSIDE_WORKER_SESSION").unwrap();
    let state = std::env::var("WAYSIDE_WORKER_STATE").unwrap();
    let count: usize = std::env::var("WAYSIDE_WORKER_COUNT")
        .unwrap()
        .parse()
        .unwrap();
    let env = env_of(&[("DRIVER", &session)]);
    for _ in 0..count {
        checkpoint(
            Path::new(&store),
            &session,
            Path::new(&state),
            Some(&env),
            b"driver memory",
        )
        .unwrap();
    }
}

#[test]
fn parallel_writers_publish_a_gapless_sequence() {
    let base = temp_dir("parallel");
    let store = base.join("store");
    let workers = 8;
    let each = 3;
    let exe = std::env::current_exe().unwrap();
    let mut children: Vec<Child> = Vec::new();
    for index in 0..workers {
        let state = make_state(
            &base.join(format!("state{index}")),
            &[("work.txt", format!("worker {index}").as_bytes())],
        );
        let child = Command::new(&exe)
            .arg("parallel_worker_entry")
            .arg("--exact")
            .arg("--nocapture")
            .env("WAYSIDE_WORKER_STORE", &store)
            .env("WAYSIDE_WORKER_SESSION", "alpha")
            .env("WAYSIDE_WORKER_STATE", &state)
            .env("WAYSIDE_WORKER_COUNT", each.to_string())
            .spawn()
            .unwrap();
        children.push(child);
    }
    for mut child in children {
        let status = child.wait().unwrap();
        assert!(status.success(), "a writer process failed: {status}");
    }
    let listed: Vec<i64> = list_checkpoints(&store, "alpha")
        .unwrap()
        .iter()
        .map(|entry| entry.sequence)
        .collect();
    let expected: Vec<i64> = (1..=(workers * each) as i64).collect();
    assert_eq!(listed, expected);
    for sequence in expected {
        assert_eq!(show(&store, "alpha", sequence).unwrap().sequence, sequence);
    }
}

#[test]
fn killed_writer_leaves_no_visible_checkpoint() {
    let base = temp_dir("killed-writer");
    let big = base.join("big-state");
    std::fs::create_dir_all(&big).unwrap();
    let payload = vec![b'x'; 8192];
    for index in 0..2500 {
        std::fs::write(big.join(format!("file{index:04}.bin")), &payload).unwrap();
    }
    let mut killed_mid_write = false;
    let mut last_store = base.join("store-never");
    for attempt in 0..5 {
        let store = base.join(format!("store{attempt}"));
        let mut child = Command::new(env!("CARGO_BIN_EXE_wayside"))
            .arg("--store")
            .arg(&store)
            .arg("checkpoint")
            .arg("victim")
            .arg("--state")
            .arg(&big)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let ck_dir = store.join("sessions").join("victim").join("checkpoints");
        let mut seen_tmp = false;
        loop {
            if ck_dir.is_dir() {
                if let Ok(entries) = std::fs::read_dir(&ck_dir) {
                    for entry in entries.flatten() {
                        if entry.file_name().to_string_lossy().starts_with(".tmp-") {
                            seen_tmp = true;
                        }
                    }
                }
            }
            if seen_tmp {
                break;
            }
            match child.try_wait().unwrap() {
                Some(_) => break,
                None => std::thread::sleep(Duration::from_millis(1)),
            }
        }
        let killed = child.try_wait().unwrap().is_none();
        if killed {
            child.kill().unwrap();
        }
        child.wait().unwrap();
        let visible = match list_checkpoints(&store, "victim") {
            Ok(entries) => entries,
            Err(Error::NotFound(_)) => Vec::new(),
            Err(error) => panic!("list after the kill failed otherwise: {error:?}"),
        };
        // A writer that finished before the kill, or was killed
        // after its rename landed, leaves a complete checkpoint
        // standing, and that is a clean outcome this attempt
        // simply did not interrupt. Every visible checkpoint
        // must read clean, which is the standing invariant, and
        // the attempt counts as caught only when the kill landed
        // mid write and nothing is visible.
        for entry in &visible {
            show(&store, "victim", entry.sequence).unwrap();
        }
        if killed && seen_tmp && visible.is_empty() {
            killed_mid_write = true;
            last_store = store.clone();
            break;
        }
    }
    assert!(killed_mid_write, "the writer was never caught mid write");
    let small = make_state(&base.join("small"), &[("a", b"a")]);
    let manifest = checkpoint(&last_store, "victim", &small, None, b"big").unwrap();
    assert_eq!(manifest.sequence, 1);
}

#[test]
fn fork_carries_content_and_records_lineage() {
    let base = temp_dir("fork-lineage");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("a.txt", b"alpha bytes"), ("dir/b.txt", b"beta")],
    );
    let env = env_of(&[("K", "V")]);
    checkpoint(&store, "alpha", &state, Some(&env), b"alpha memory").unwrap();
    std::fs::write(state.join("a.txt"), b"changed later").unwrap();
    checkpoint(&store, "alpha", &state, None, b"later memory").unwrap();
    let manifest = fork(&store, "alpha", 1, "beta").unwrap();
    assert_eq!(manifest.session, "beta");
    assert_eq!(manifest.sequence, 1);
    let lineage = manifest.forked_from.clone().unwrap();
    assert_eq!(lineage.session, "alpha");
    assert_eq!(lineage.sequence, 1);
    let listed: Vec<i64> = list_checkpoints(&store, "beta")
        .unwrap()
        .iter()
        .map(|entry| entry.sequence)
        .collect();
    assert_eq!(listed, [1]);
    let from_alpha = base.join("from-alpha");
    let from_beta = base.join("from-beta");
    restore(&store, "alpha", 1, &from_alpha).unwrap();
    restore(&store, "beta", 1, &from_beta).unwrap();
    assert_eq!(hash_tree(&from_alpha), hash_tree(&from_beta));
    assert_eq!(
        std::fs::read(from_beta.join("a.txt")).unwrap(),
        b"alpha bytes"
    );
}

#[test]
fn fork_refuses_an_existing_session() {
    let base = temp_dir("fork-existing");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    checkpoint(&store, "beta", &state, None, b"").unwrap();
    let error = expect_error(fork(&store, "alpha", 1, "beta"));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert_eq!(
        error.to_string(),
        format!(
            "session beta already holds a checkpoint in the store at {}, so fork will not overwrite it",
            store.display()
        )
    );
}

#[test]
fn fork_refuses_when_the_new_session_position_is_a_regular_file() {
    // WS-P71: the same creation refusal at the fork seat, the
    // regular file standing at the new session's position. The
    // file passes the link check, the source checkpoint reads
    // verified, and the creation refuses.
    let base = temp_dir("fork-session-position-file");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    std::fs::write(store.join("sessions").join("beta"), b"planted").unwrap();
    let error = expect_error(fork(&store, "alpha", 1, "beta"));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error.to_string().contains(&format!(
            "the store at {} cannot be written",
            store.display()
        )),
        "{error}"
    );
}

#[test]
fn fork_refuses_a_corrupt_source_and_creates_nothing() {
    let base = temp_dir("fork-corrupt");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"original")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let payload = checkpoint_dir(&store, "alpha", 1)
        .join("files")
        .join("a.txt");
    let mut damaged = std::fs::read(&payload).unwrap();
    damaged[0] ^= 0xff;
    std::fs::write(&payload, &damaged).unwrap();
    let error = expect_error(fork(&store, "alpha", 1, "beta"));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(!store.join("sessions").join("beta").exists());
}

#[test]
fn rewind_restores_an_earlier_state() {
    let base = temp_dir("rewind-earlier");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"version one")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    std::fs::write(state.join("a.txt"), b"version two").unwrap();
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    std::fs::write(state.join("a.txt"), b"version three").unwrap();
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let target = base.join("target");
    rewind(&store, "alpha", 1, &target).unwrap();
    assert_eq!(std::fs::read(target.join("a.txt")).unwrap(), b"version one");
}

#[test]
fn rewind_refuses_the_newest_and_a_missing_sequence() {
    let base = temp_dir("rewind-refusals");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let error = expect_error(rewind(&store, "alpha", 2, &base.join("t1")));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    let error = expect_error(rewind(&store, "alpha", 9, &base.join("t2")));
    assert!(matches!(error, Error::NotFound(_)), "{error:?}");
}

#[test]
fn rewind_refuses_a_session_holding_no_checkpoints() {
    // WS-A76: a session directory standing with no published
    // checkpoints draws rewind's own refusal, which names the
    // session as holding no checkpoints. On a rewind that
    // dropped its empty listing check, the position judgement
    // would draw the missing sequence refusal for a session
    // that holds no checkpoint at all, and this pin would fail.
    let base = temp_dir("rewind-empty-session");
    let store = base.join("store");
    std::fs::create_dir_all(store.join("sessions").join("alpha").join("checkpoints")).unwrap();
    let target = base.join("target");
    let error = expect_error(rewind(&store, "alpha", 1, &target));
    assert!(matches!(error, Error::NotFound(_)), "{error:?}");
    assert_eq!(
        error.to_string(),
        format!(
            "session alpha holds no checkpoints in the store at {}",
            store.display()
        )
    );
    assert!(!target.exists());
}

#[test]
fn cli_checkpoint_restore_round_trip() {
    let base = temp_dir("cli-round-trip");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"cli bytes")]);
    let memory_file = base.join("memory.txt");
    std::fs::write(&memory_file, b"cli memory").unwrap();
    let result = run_cli(
        &store,
        &[
            "checkpoint",
            "alpha",
            "--state",
            state.to_str().unwrap(),
            "--memory",
            memory_file.to_str().unwrap(),
            "--env",
            "MODE=cli",
        ],
    );
    assert_eq!(result.status, 0, "{}", result.stderr);
    assert_eq!(result.stdout.trim(), "session alpha checkpoint 1");
    let result = run_cli(&store, &["list", "alpha"]);
    assert_eq!(result.status, 0, "{}", result.stderr);
    let lines: Vec<&str> = result.stdout.trim().lines().collect();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].split(' ').next().unwrap(), "1");
    let result = run_cli(&store, &["show", "alpha", "1"]);
    assert_eq!(result.status, 0, "{}", result.stderr);
    let shown: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(shown["env"], serde_json::json!({"MODE": "cli"}));
    let target = base.join("target");
    let result = run_cli(
        &store,
        &[
            "restore",
            "alpha",
            "1",
            "--target",
            target.to_str().unwrap(),
        ],
    );
    assert_eq!(result.status, 0, "{}", result.stderr);
    assert_eq!(std::fs::read(target.join("a.txt")).unwrap(), b"cli bytes");
    assert_eq!(
        std::fs::read(target.join("wayside.memory")).unwrap(),
        b"cli memory"
    );
}

#[test]
fn cli_reports_a_corrupt_manifest_without_a_traceback() {
    let base = temp_dir("cli-corrupt");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let result = run_cli(
        &store,
        &["checkpoint", "alpha", "--state", state.to_str().unwrap()],
    );
    assert_eq!(result.status, 0);
    std::fs::write(manifest_path(&store, "alpha", 1), b"\xff\xfe broken").unwrap();
    let result = run_cli(&store, &["show", "alpha", "1"]);
    assert_eq!(result.status, 2);
    assert!(result.stderr.starts_with("error:"), "{}", result.stderr);
    assert!(!result.stderr.contains("Traceback"));
}

#[test]
fn cli_refuses_an_unsafe_session_id_without_a_traceback() {
    let base = temp_dir("cli-unsafe-id");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let result = run_cli(
        &store,
        &[
            "checkpoint",
            "../escape",
            "--state",
            state.to_str().unwrap(),
        ],
    );
    assert_eq!(result.status, 2);
    assert!(result.stderr.starts_with("error:"), "{}", result.stderr);
    assert!(!result.stderr.contains("Traceback"));
    assert!(!base.join("escape").exists());
}

/// WS-A13: an argument that is not valid Unicode meets the
/// binary's clean refusal surface, one error line at exit 2
/// naming the argument by its position, not a panic. On the
/// code this pin was written against, collecting the argument
/// vector through std::env::args panicked on this argument.
#[cfg(unix)]
#[test]
fn cli_refuses_a_non_unicode_argument_without_a_panic() {
    use std::os::unix::ffi::OsStringExt;

    let base = temp_dir("cli-non-unicode");
    let store = base.join("store");
    let bad = std::ffi::OsString::from_vec(vec![b'l', 0xff, b's', b't']);
    let output = Command::new(env!("CARGO_BIN_EXE_wayside"))
        .arg("--store")
        .arg(&store)
        .arg(bad)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(output.status.code().unwrap_or(-1), 2, "{stderr}");
    assert!(
        stderr.contains("argument 3 is not valid Unicode"),
        "{stderr}"
    );
    assert!(!stderr.contains("panicked"), "{stderr}");
}

// Scoped to Unix in WS-S1 because the six store-link pins below
// stage Unix symlinks via std::os::unix::fs::symlink (WS-25).
#[cfg(unix)]
#[test]
fn checkpoint_refuses_a_symlinked_session_directory() {
    let base = temp_dir("write-link-session");
    let store = base.join("store");
    let outside = base.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(store.join("sessions")).unwrap();
    std::os::unix::fs::symlink(&outside, store.join("sessions").join("ghost")).unwrap();
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let error = expect_error(checkpoint(&store, "ghost", &state, None, b""));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error.message().contains("the store is corrupt,"),
        "{}",
        error.message()
    );
    assert!(
        error.message().contains(
            "is a symbolic link, and the store holds only real directories and regular files"
        ),
        "{}",
        error.message()
    );
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn reads_refuse_a_symlinked_session_directory() {
    let base = temp_dir("read-link-session");
    let store = base.join("store");
    let planted = base.join("planted");
    let state = make_state(&base.join("state"), &[("planted.txt", b"outside-bytes")]);
    checkpoint(&planted, "ghost", &state, None, b"").unwrap();
    std::fs::create_dir_all(store.join("sessions")).unwrap();
    std::os::unix::fs::symlink(
        planted.join("sessions").join("ghost"),
        store.join("sessions").join("ghost"),
    )
    .unwrap();
    let error = expect_error(list_checkpoints(&store, "ghost"));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error.message().contains("the store is corrupt,"),
        "{}",
        error.message()
    );
    assert!(
        error.message().contains(
            "is a symbolic link, and the store holds only real directories and regular files"
        ),
        "{}",
        error.message()
    );
    let error = expect_error(show(&store, "ghost", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error.message().contains("the store is corrupt,"),
        "{}",
        error.message()
    );
    assert!(
        error.message().contains(
            "is a symbolic link, and the store holds only real directories and regular files"
        ),
        "{}",
        error.message()
    );
    let target = base.join("target");
    let error = expect_error(restore(&store, "ghost", 1, &target));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error.message().contains("the store is corrupt,"),
        "{}",
        error.message()
    );
    assert!(
        error.message().contains(
            "is a symbolic link, and the store holds only real directories and regular files"
        ),
        "{}",
        error.message()
    );
    assert!(!target.exists());
}

#[cfg(unix)]
#[test]
fn reads_and_writes_refuse_a_symlinked_checkpoints_directory() {
    let base = temp_dir("link-checkpoints");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let ckpts = store.join("sessions").join("alpha").join("checkpoints");
    let moved = base.join("moved-checkpoints");
    std::fs::rename(&ckpts, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &ckpts).unwrap();
    let error = expect_error(list_checkpoints(&store, "alpha"));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error.message().contains("the store is corrupt,"),
        "{}",
        error.message()
    );
    assert!(
        error.message().contains(
            "is a symbolic link, and the store holds only real directories and regular files"
        ),
        "{}",
        error.message()
    );
    let error = expect_error(checkpoint(&store, "alpha", &state, None, b""));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error.message().contains("the store is corrupt,"),
        "{}",
        error.message()
    );
    assert!(
        error.message().contains(
            "is a symbolic link, and the store holds only real directories and regular files"
        ),
        "{}",
        error.message()
    );
    let mut names: Vec<String> = std::fs::read_dir(&moved)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["000001"]);
}

#[cfg(unix)]
#[test]
fn reads_refuse_a_symlinked_sequence_directory() {
    let base = temp_dir("link-sequence");
    let store = base.join("store");
    let planted = base.join("planted");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    checkpoint(&planted, "alpha", &state, None, b"").unwrap();
    let link = checkpoint_dir(&store, "alpha", 2);
    std::fs::remove_dir_all(&link).unwrap();
    std::os::unix::fs::symlink(checkpoint_dir(&planted, "alpha", 1), &link).unwrap();
    let error = expect_error(show(&store, "alpha", 2));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error.message().contains("the store is corrupt,"),
        "{}",
        error.message()
    );
    assert!(
        error.message().contains(
            "is a symbolic link, and the store holds only real directories and regular files"
        ),
        "{}",
        error.message()
    );
    let error = expect_error(list_checkpoints(&store, "alpha"));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error.message().contains("the store is corrupt,"),
        "{}",
        error.message()
    );
    assert!(
        error.message().contains(
            "is a symbolic link, and the store holds only real directories and regular files"
        ),
        "{}",
        error.message()
    );
    let target = base.join("target");
    let error = expect_error(restore(&store, "alpha", 2, &target));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error.message().contains("the store is corrupt,"),
        "{}",
        error.message()
    );
    assert!(
        error.message().contains(
            "is a symbolic link, and the store holds only real directories and regular files"
        ),
        "{}",
        error.message()
    );
    assert!(!target.exists());
}

#[cfg(unix)]
#[test]
fn reads_refuse_a_symlinked_manifest() {
    let base = temp_dir("link-manifest");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let path = manifest_path(&store, "alpha", 1);
    let copy = base.join("manifest-copy.json");
    std::fs::copy(&path, &copy).unwrap();
    std::fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(&copy, &path).unwrap();
    let error = expect_error(show(&store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error.message().contains("the store is corrupt,"),
        "{}",
        error.message()
    );
    assert!(
        error.message().contains(
            "is a symbolic link, and the store holds only real directories and regular files"
        ),
        "{}",
        error.message()
    );
}

#[cfg(unix)]
#[test]
fn restore_refuses_a_symlinked_payload() {
    let base = temp_dir("link-payload");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"same bytes")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let payload = checkpoint_dir(&store, "alpha", 1)
        .join("files")
        .join("a.txt");
    let twin = base.join("twin.txt");
    std::fs::write(&twin, b"same bytes").unwrap();
    std::fs::remove_file(&payload).unwrap();
    std::os::unix::fs::symlink(&twin, &payload).unwrap();
    let target = base.join("target");
    let error = expect_error(restore(&store, "alpha", 1, &target));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error.message().contains("the store is corrupt,"),
        "{}",
        error.message()
    );
    assert!(
        error.message().contains(
            "is a symbolic link, and the store holds only real directories and regular files"
        ),
        "{}",
        error.message()
    );
    assert!(!target.exists());
}

#[cfg(unix)]
#[test]
fn checkpoint_refuses_a_symlinked_sessions_directory() {
    // WS-P97: the sessions directory itself is the first seat
    // check_session_links judges, and no standing pin plants a
    // link there, so the store link sentence stood unstaged at
    // that seat whole. The lock creates the store root and its
    // lock file only, so the sessions entry can stand as a link
    // before checkpoint answers at the link check.
    let base = temp_dir("write-link-sessions");
    let store = base.join("store");
    let outside = base.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(&store).unwrap();
    std::os::unix::fs::symlink(&outside, store.join("sessions")).unwrap();
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let error = expect_error(checkpoint(&store, "alpha", &state, None, b""));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error.message().contains("the store is corrupt,"),
        "{}",
        error.message()
    );
    assert!(
        error.message().contains("the sessions directory"),
        "{}",
        error.message()
    );
    assert!(
        error.message().contains(
            "is a symbolic link, and the store holds only real directories and regular files"
        ),
        "{}",
        error.message()
    );
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn checkpoint_refuses_a_symlinked_publish_name() {
    // WS-P99: publish opens with a link arm ahead of its
    // assembly, and no standing pin plants a link at a
    // checkpoint's publish name, so that arm stood exercised
    // by no staging. A dangling link at the next sequence's
    // name counts nothing toward the published listing, whose
    // directory test follows links, so the assignment under
    // the lock takes that very sequence and the link arm
    // fires on it ahead of any byte assembled.
    let base = temp_dir("link-publish-name");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let name = checkpoint_dir(&store, "alpha", 2);
    std::os::unix::fs::symlink(base.join("missing-target"), &name).unwrap();
    let error = expect_error(checkpoint(&store, "alpha", &state, None, b""));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error.message().contains(
            "checkpoint 2 of session alpha cannot be published, a symbolic link stands at its name in the store"
        ),
        "{}",
        error.message()
    );
    assert!(std::fs::symlink_metadata(&name)
        .unwrap()
        .file_type()
        .is_symlink());
}

fn reserved_recorded_name_case(tag: &str, reserved: &str) {
    let base = temp_dir(tag);
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"payload-bytes-here")]);
    let env = env_of(&[("K", "V")]);
    checkpoint(&store, "alpha", &state, Some(&env), b"the memory").unwrap();
    let ck = checkpoint_dir(&store, "alpha", 1);
    std::fs::rename(
        ck.join("files").join("a.txt"),
        ck.join("files").join(reserved),
    )
    .unwrap();
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["files"][0]["path"] = serde_json::json!(reserved);
    });
    let error = expect_error(show(&store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    let target = base.join("target");
    let error = expect_error(restore(&store, "alpha", 1, &target));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(!target.exists());
}

#[test]
fn manifest_recording_a_reserved_name_is_refused_wayside_env() {
    reserved_recorded_name_case("reserved-env", "wayside.env");
}

#[test]
fn manifest_recording_a_reserved_name_is_refused_wayside_memory() {
    reserved_recorded_name_case("reserved-memory", "wayside.memory");
}

#[test]
fn a_nested_reserved_name_restores_as_a_payload() {
    let base = temp_dir("nested-reserved");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("sub/wayside.env", b"nested payload")],
    );
    let env = env_of(&[("K", "V")]);
    checkpoint(&store, "alpha", &state, Some(&env), b"").unwrap();
    let target = base.join("target");
    restore(&store, "alpha", 1, &target).unwrap();
    assert_eq!(
        std::fs::read(target.join("sub").join("wayside.env")).unwrap(),
        b"nested payload"
    );
    let env_text = std::fs::read_to_string(target.join("wayside.env")).unwrap();
    assert!(env_text.contains("K=V"));
}

#[test]
fn sequences_past_a_million_stay_visible() {
    let base = temp_dir("past-million");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    copy_tree(
        &checkpoint_dir(&store, "alpha", 1),
        &checkpoint_dir(&store, "alpha", 999999),
    );
    damage_manifest_json(&store, "alpha", 999999, &|value| {
        value["sequence"] = serde_json::json!(999999);
    });
    let first = checkpoint(&store, "alpha", &state, None, b"").unwrap();
    assert_eq!(first.sequence, 1000000);
    let second = checkpoint(&store, "alpha", &state, None, b"").unwrap();
    assert_eq!(second.sequence, 1000001);
    let listed: Vec<i64> = list_checkpoints(&store, "alpha")
        .unwrap()
        .iter()
        .map(|entry| entry.sequence)
        .collect();
    assert_eq!(listed, [1, 999999, 1000000, 1000001]);
    assert_eq!(show(&store, "alpha", 1000000).unwrap().sequence, 1000000);
}

#[test]
fn a_sequence_directory_without_a_manifest_is_corruption() {
    let base = temp_dir("manifestless");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    std::fs::create_dir_all(checkpoint_dir(&store, "alpha", 5)).unwrap();
    let error = expect_error(list_checkpoints(&store, "alpha"));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(error.message().contains("manifest"), "{}", error.message());
    let error = expect_error(show(&store, "alpha", 5));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    let error = expect_error(restore(&store, "alpha", 5, &base.join("target")));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    let manifest = checkpoint(&store, "alpha", &state, None, b"").unwrap();
    assert_eq!(manifest.sequence, 6);
}

#[test]
fn sequence_allocation_at_the_top_of_the_range_still_assigns() {
    let base = temp_dir("seq-top");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    std::fs::create_dir_all(checkpoint_dir(&store, "alpha", i64::MAX - 1)).unwrap();
    let manifest = checkpoint(&store, "alpha", &state, None, b"").unwrap();
    assert_eq!(manifest.sequence, i64::MAX);
    assert!(checkpoint_dir(&store, "alpha", i64::MAX).is_dir());
    assert_eq!(show(&store, "alpha", i64::MAX).unwrap().sequence, i64::MAX);
}

#[test]
fn sequence_allocation_past_the_top_of_the_range_is_refused() {
    let base = temp_dir("seq-past-top");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    std::fs::create_dir_all(checkpoint_dir(&store, "alpha", i64::MAX)).unwrap();
    let error = expect_error(checkpoint(&store, "alpha", &state, None, b""));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert_eq!(error.exit_code(), 1);
    assert!(
        error
            .message()
            .contains("no sequence past it can be assigned"),
        "{}",
        error.message()
    );
    let mut names: Vec<String> =
        std::fs::read_dir(store.join("sessions").join("alpha").join("checkpoints"))
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
    names.sort();
    assert_eq!(names, ["000001", "9223372036854775807"]);
}

fn wrong_typed_value_case(tag: &str, damage: &dyn Fn(&mut serde_json::Value)) -> Error {
    let base = temp_dir(tag);
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let env = env_of(&[("K", "V")]);
    checkpoint(&store, "alpha", &state, Some(&env), b"").unwrap();
    damage_manifest_json(&store, "alpha", 1, damage);
    let error = expect_error(show(&store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    error
}

#[test]
fn manifest_with_a_wrong_typed_value_is_refused_size_as_string() {
    let error = wrong_typed_value_case("type-size", &|value| {
        value["files"][0]["size"] = serde_json::json!("3");
    });
    assert!(
        error
            .message()
            .contains("the file entry for a.txt carries no sound size"),
        "{}",
        error.message()
    );
}

#[test]
fn manifest_with_a_non_hex_hash_is_refused_file_entry() {
    let error = wrong_typed_value_case("type-hash-nonhex", &|value| {
        let mut sha = String::from("g");
        sha.push_str(&"0".repeat(63));
        value["files"][0]["sha256"] = serde_json::json!(sha);
    });
    assert!(
        error
            .message()
            .contains("the file entry for a.txt carries no sound SHA-256"),
        "{}",
        error.message()
    );
}

#[test]
fn manifest_with_a_wrong_typed_value_is_refused_env_as_list() {
    wrong_typed_value_case("type-env", &|value| {
        value["env"] = serde_json::json!(["K=V"]);
    });
}

#[test]
fn manifest_with_an_unsound_env_key_is_refused() {
    let error = wrong_typed_value_case("type-env-key", &|value| {
        value["env"] = serde_json::json!({"1BAD": "V"});
    });
    assert!(
        error
            .message()
            .contains("the env key '1BAD' is not a sound env name"),
        "{}",
        error.message()
    );
}

#[test]
fn manifest_with_a_newline_env_value_is_refused() {
    let error = wrong_typed_value_case("type-env-newline", &|value| {
        value["env"] = serde_json::json!({"BAD": "first\nsecond"});
    });
    assert!(
        error
            .message()
            .contains("the env value for BAD is not a single line of text"),
        "{}",
        error.message()
    );
}

#[test]
fn manifest_with_a_numeric_env_value_is_refused() {
    let error = wrong_typed_value_case("type-env-number", &|value| {
        value["env"] = serde_json::json!({"K": 3});
    });
    assert!(
        error
            .message()
            .contains("the env value for K is not a single line of text"),
        "{}",
        error.message()
    );
}

#[test]
fn manifest_with_a_wrong_typed_value_is_refused_files_as_object() {
    wrong_typed_value_case("type-files", &|value| {
        value["files"] = serde_json::json!({});
    });
}

#[test]
fn manifest_with_a_wrong_typed_value_is_refused_sequence_as_string() {
    wrong_typed_value_case("type-sequence", &|value| {
        value["sequence"] = serde_json::json!("1");
    });
}

#[test]
fn manifest_with_a_wrong_typed_value_is_refused_created_at_not_text() {
    let error = wrong_typed_value_case("type-created-num", &|value| {
        value["created_at"] = serde_json::json!(12345);
    });
    assert!(
        error.message().contains("the created_at is not text"),
        "{}",
        error.message()
    );
}

#[test]
fn manifest_with_a_wrong_typed_value_is_refused_created_at_unparseable() {
    let error = wrong_typed_value_case("type-created-text", &|value| {
        value["created_at"] = serde_json::json!("not a timestamp");
    });
    assert!(
        error
            .message()
            .contains("the created_at does not parse as a timestamp"),
        "{}",
        error.message()
    );
}

#[test]
fn manifest_with_an_extra_memory_field_is_refused() {
    let error = wrong_typed_value_case("type-memory-extra", &|value| {
        value["memory"]["extra"] = serde_json::json!(1);
    });
    assert!(
        error
            .message()
            .contains("the memory entry does not carry exactly sha256 and size"),
        "{}",
        error.message()
    );
}

#[test]
fn manifest_with_an_extra_file_field_is_refused() {
    let error = wrong_typed_value_case("type-file-extra", &|value| {
        value["files"][0]["extra"] = serde_json::json!(1);
    });
    assert!(
        error
            .message()
            .contains("a file entry does not carry exactly path and sha256 and size"),
        "{}",
        error.message()
    );
}

#[test]
fn manifest_with_an_uppercase_z_zone_is_accepted() {
    let base = temp_dir("created-zulu");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["created_at"] = serde_json::json!("2026-11-02T10:00:00Z");
    });
    let manifest = show(&store, "alpha", 1).unwrap();
    assert_eq!(manifest.created_at, "2026-11-02T10:00:00Z");
}

// WS-P40, the accepting side of the port amendment's timestamp
// family. The amendment takes a space separator and a lowercase t
// in place of the T beside the T itself, and a numeric offset away
// from zero beside the uppercase Z, and the pin above fed the T
// and Z shape alone.

#[test]
fn manifest_with_a_space_separator_timestamp_is_accepted() {
    let base = temp_dir("created-space");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["created_at"] = serde_json::json!("2026-11-02 10:00:00Z");
    });
    let manifest = show(&store, "alpha", 1).unwrap();
    assert_eq!(manifest.created_at, "2026-11-02 10:00:00Z");
}

#[test]
fn manifest_with_a_lowercase_t_separator_timestamp_is_accepted() {
    let base = temp_dir("created-lower-t");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["created_at"] = serde_json::json!("2026-11-02t10:00:00Z");
    });
    let manifest = show(&store, "alpha", 1).unwrap();
    assert_eq!(manifest.created_at, "2026-11-02t10:00:00Z");
}

#[test]
fn manifest_with_a_nonzero_offset_timestamp_is_accepted() {
    let base = temp_dir("created-offset");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["created_at"] = serde_json::json!("2026-11-02T10:00:00+05:30");
    });
    let manifest = show(&store, "alpha", 1).unwrap();
    assert_eq!(manifest.created_at, "2026-11-02T10:00:00+05:30");
}

#[test]
fn manifest_with_a_lowercase_z_zone_is_refused() {
    wrong_typed_value_case("created-lower-z", &|value| {
        value["created_at"] = serde_json::json!("2026-11-02T10:00:00z");
    });
}

#[test]
fn manifest_with_a_lowercase_z_zone_after_a_fraction_is_refused() {
    wrong_typed_value_case("created-lower-z-frac", &|value| {
        value["created_at"] = serde_json::json!("2026-11-02T10:00:00.5z");
    });
}

// A leap second count of 60 in the seconds field and a year of zero
// are two more shapes the Python reader refused that the RFC 3339
// parser underneath this port takes, found by the CodeRabbit pass on
// the repair head. Both read corrupt, exactly Python's class.

#[test]
fn manifest_with_a_leap_second_is_refused() {
    wrong_typed_value_case("created-leap-second", &|value| {
        value["created_at"] = serde_json::json!("2026-11-02T23:59:60+00:00");
    });
}

#[test]
fn manifest_with_a_year_of_zero_is_refused() {
    wrong_typed_value_case("created-year-zero", &|value| {
        value["created_at"] = serde_json::json!("0000-01-01T00:00:00+00:00");
    });
}

// WS-P40, the refusing side of the same family. The amendment
// requires the offset and refuses a date alone and a fraction
// written with a comma separator, and no pin fed those shapes.

#[test]
fn manifest_with_a_date_alone_timestamp_is_refused() {
    wrong_typed_value_case("created-date-alone", &|value| {
        value["created_at"] = serde_json::json!("2026-11-02");
    });
}

#[test]
fn manifest_with_a_timestamp_carrying_no_offset_is_refused() {
    wrong_typed_value_case("created-no-offset", &|value| {
        value["created_at"] = serde_json::json!("2026-11-02T10:00:00");
    });
}

#[test]
fn manifest_with_a_comma_fraction_timestamp_is_refused() {
    wrong_typed_value_case("created-comma-fraction", &|value| {
        value["created_at"] = serde_json::json!("2026-11-02T10:00:00,5+00:00");
    });
}

fn session_id_accepted_case(tag: &str, good_id: &str) {
    let base = temp_dir(tag);
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let manifest = checkpoint(&store, good_id, &state, None, b"").unwrap();
    assert_eq!(manifest.session, good_id);
}

#[test]
fn session_id_accepting_edges_single_character() {
    session_id_accepted_case("id-single", "a");
}

#[test]
fn session_id_accepting_edges_exactly_64_characters() {
    session_id_accepted_case("id-64", &"x".repeat(64));
}

#[test]
fn session_id_accepting_edges_hyphen_underscore_digit() {
    session_id_accepted_case("id-mixed", "a-b_2");
}

#[test]
fn session_ids_ending_in_a_separator_are_refused_trailing_hyphen() {
    let base = temp_dir("id-trail-hyphen");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let error = expect_error(checkpoint(&base.join("store"), "a-", &state, None, b""));
    assert!(matches!(error, Error::InvalidName(_)), "{error:?}");
}

#[test]
fn session_ids_ending_in_a_separator_are_refused_trailing_underscore() {
    let base = temp_dir("id-trail-underscore");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let error = expect_error(checkpoint(&base.join("store"), "a_", &state, None, b""));
    assert!(matches!(error, Error::InvalidName(_)), "{error:?}");
}

// Scoped to Unix in WS-S1 because the test stages a POSIX FIFO
// via libc::mkfifo (WS-25).
#[cfg(unix)]
#[test]
fn cli_memory_fifo_is_refused_promptly() {
    let base = temp_dir("cli-memory-fifo");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let fifo = base.join("memory.fifo");
    let c_path = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o644) }, 0);
    let result = run_cli_timed(
        &store,
        &[
            "checkpoint",
            "alpha",
            "--state",
            state.to_str().unwrap(),
            "--memory",
            fifo.to_str().unwrap(),
        ],
        Duration::from_secs(20),
    );
    assert_eq!(result.status, 1);
    assert!(result.stderr.starts_with("error:"), "{}", result.stderr);
    assert!(
        result.stderr.contains("not a regular file"),
        "{}",
        result.stderr
    );
    assert!(!result.stderr.contains("Traceback"));
}

#[test]
fn cli_memory_directory_and_missing_file_are_refused() {
    let base = temp_dir("cli-memory-shapes");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let result = run_cli_timed(
        &store,
        &[
            "checkpoint",
            "alpha",
            "--state",
            state.to_str().unwrap(),
            "--memory",
            base.to_str().unwrap(),
        ],
        Duration::from_secs(20),
    );
    assert_eq!(result.status, 1);
    assert!(result.stderr.starts_with("error:"), "{}", result.stderr);
    assert!(!result.stderr.contains("Traceback"));
    let missing = base.join("no-memory-here");
    let result = run_cli_timed(
        &store,
        &[
            "checkpoint",
            "alpha",
            "--state",
            state.to_str().unwrap(),
            "--memory",
            missing.to_str().unwrap(),
        ],
        Duration::from_secs(20),
    );
    assert_eq!(result.status, 1);
    assert!(result.stderr.starts_with("error:"), "{}", result.stderr);
    assert!(!result.stderr.contains("Traceback"));
}

#[test]
fn cli_sequence_errors_share_the_invalid_name_exit_code() {
    let base = temp_dir("cli-sequence");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let result = run_cli(
        &store,
        &["checkpoint", "alpha", "--state", state.to_str().unwrap()],
    );
    assert_eq!(result.status, 0);
    let target = base.join("target");
    for bad in ["abc", "0"] {
        let result = run_cli(
            &store,
            &[
                "restore",
                "alpha",
                bad,
                "--target",
                target.to_str().unwrap(),
            ],
        );
        assert_eq!(result.status, 2);
        assert!(result.stderr.starts_with("error:"), "{}", result.stderr);
        assert!(
            result.stderr.contains("invalid sequence"),
            "{}",
            result.stderr
        );
    }
    assert!(!target.exists());
}

// WS-A8, the accepted shapes: the sequence argument's parser
// takes the shapes Python's int conversion takes, an optional
// sign, a leading zero, single underscores between digits,
// and padding by the six ASCII whitespace characters, and
// those shapes stand pinned here beside the refusal pins.
// On a parser simplified to a plain integer parse, every
// spelling below is refused and this pin fails.

#[test]
fn cli_sequence_accepts_the_python_int_ascii_shapes() {
    let base = temp_dir("cli-sequence-shapes");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let result = run_cli(
        &store,
        &["checkpoint", "alpha", "--state", state.to_str().unwrap()],
    );
    assert_eq!(result.status, 0, "{}", result.stderr);
    for spelling in ["+1", "01", " 1", "1 ", "\t1", "1\n", "\r1", "\u{b}1\u{c}"] {
        let shown = run_cli(&store, &["show", "alpha", spelling]);
        assert_eq!(shown.status, 0, "{spelling:?}: {}", shown.stderr);
        let value: serde_json::Value = serde_json::from_str(&shown.stdout).unwrap();
        assert_eq!(value["sequence"].as_i64(), Some(1), "{spelling:?}");
    }
    // The underscore shape names the value it spells: 1_0 is
    // checkpoint 10, which the session does not hold, so the
    // refusal that answers is the not found refusal for 10,
    // not the parser's invalid sequence refusal.
    let shown = run_cli(&store, &["show", "alpha", "1_0"]);
    assert_eq!(shown.status, 2);
    assert!(
        shown
            .stderr
            .contains("holds no checkpoint 10 in the store at "),
        "{}",
        shown.stderr
    );
    assert!(
        !shown.stderr.contains("invalid sequence"),
        "{}",
        shown.stderr
    );
}

// WS-A8, the near misses: the shapes the parser refuses at
// its own site, each drawing the quoted invalid sequence
// message the parse refusal carries, where a value the
// parser accepts and the library's judgement refuses draws
// the unquoted one. On a parser whose underscore arm is
// loosened, the underscore shapes below are accepted and
// this pin fails.

#[test]
fn cli_sequence_refuses_the_python_int_near_misses() {
    let base = temp_dir("cli-sequence-misses");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let result = run_cli(
        &store,
        &["checkpoint", "alpha", "--state", state.to_str().unwrap()],
    );
    assert_eq!(result.status, 0, "{}", result.stderr);
    for spelling in ["1__0", "_1", "1_", "+_1", "1 0", ""] {
        let shown = run_cli(&store, &["show", "alpha", spelling]);
        assert_eq!(shown.status, 2, "{spelling:?}");
        let message = format!("invalid sequence '{spelling}', use a positive integer");
        assert!(
            shown.stderr.contains(&message),
            "{spelling:?}: {}",
            shown.stderr
        );
    }
    // A negative value parses and is refused by the value
    // judgement instead, with the unquoted message.
    let shown = run_cli(&store, &["show", "alpha", "-1"]);
    assert_eq!(shown.status, 2);
    assert!(
        shown
            .stderr
            .contains("invalid sequence -1, use a positive integer"),
        "{}",
        shown.stderr
    );
    assert!(
        !shown.stderr.contains("invalid sequence '"),
        "{}",
        shown.stderr
    );
}

// WS-P60: the negative number classification admits exactly
// the matcher's two shapes. A body carrying two dots or
// ending in a dot is option like, so the sequence place
// draws the parser's required argument error and an
// option's value seat refuses the token, while the two
// admitted shapes still reach the sequence judgement. On
// the dot stripping classification every damage case below
// is taken as a positional or as a value and this pin
// fails.

#[test]
fn cli_classes_only_the_matchers_two_negative_shapes_as_positional() {
    let base = temp_dir("cli-negative-shapes");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let result = run_cli(
        &store,
        &["checkpoint", "alpha", "--state", state.to_str().unwrap()],
    );
    assert_eq!(result.status, 0, "{}", result.stderr);
    for spelling in ["-1.2.3", "-1."] {
        let shown = run_cli(&store, &["show", "alpha", spelling]);
        assert_eq!(shown.status, 2, "{spelling:?}");
        assert!(
            shown
                .stderr
                .contains("the following arguments are required: sequence"),
            "{spelling:?}: {}",
            shown.stderr
        );
    }
    let output = Command::new(env!("CARGO_BIN_EXE_wayside"))
        .args(["--store", "-1.2.3", "list", "alpha"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("argument --store: expected one argument"),
        "{stderr}"
    );
    for (spelling, message) in [
        ("-1.5", "invalid sequence '-1.5', use a positive integer"),
        ("-3", "invalid sequence -3, use a positive integer"),
        ("-.5", "invalid sequence '-.5', use a positive integer"),
    ] {
        let shown = run_cli(&store, &["show", "alpha", spelling]);
        assert_eq!(shown.status, 2, "{spelling:?}");
        assert!(
            shown.stderr.contains(message),
            "{spelling:?}: {}",
            shown.stderr
        );
    }
}

// WS-A45: the parser's equals form. An option's value may ride
// on the option token itself, split at the first equals sign,
// and --env keeps everything after its own first equals sign as
// the pair. The store option takes the same form at the top
// level.
#[test]
fn cli_accepts_options_in_the_equals_form() {
    let base = temp_dir("cli-equals");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let memory_file = base.join("memory.txt");
    std::fs::write(&memory_file, b"cli memory").unwrap();
    let state_arg = format!("--state={}", state.display());
    let memory_arg = format!("--memory={}", memory_file.display());
    let result = run_cli(
        &store,
        &[
            "checkpoint",
            "alpha",
            &state_arg,
            &memory_arg,
            "--env=MODE=cli",
        ],
    );
    assert_eq!(result.status, 0, "{}", result.stderr);
    assert_eq!(result.stdout.trim(), "session alpha checkpoint 1");
    let shown = run_cli(&store, &["show", "alpha", "1"]);
    assert_eq!(shown.status, 0, "{}", shown.stderr);
    let value: serde_json::Value = serde_json::from_str(&shown.stdout).unwrap();
    assert_eq!(value["env"], serde_json::json!({"MODE": "cli"}));
    assert_eq!(value["memory"]["size"].as_i64(), Some(10));
    assert_eq!(
        value["memory"]["sha256"].as_str(),
        Some("db0e389c306df2e7e451ffc04c4c5d46e171afbb1b436d3611b141bc3ba319ae")
    );
    let output = Command::new(env!("CARGO_BIN_EXE_wayside"))
        .arg(format!("--store={}", store.display()))
        .args(["list", "alpha"])
        .output()
        .unwrap();
    assert_eq!(output.status.code().unwrap_or(-1), 0);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(stdout.starts_with("1 "), "{stdout}");
}

// WS-A45: extras are the top level parser's report. An unknown
// long option and a surplus positional both land in the extras,
// and both are reported at exit 2 under the main usage, naming
// the token as typed.
#[test]
fn cli_reports_unrecognized_arguments_at_the_top_level() {
    let base = temp_dir("cli-extras");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let result = run_cli(&store, &["list", "alpha", "--bogus"]);
    assert_eq!(result.status, 2);
    assert!(
        result.stderr.starts_with("usage: wayside"),
        "{}",
        result.stderr
    );
    assert!(
        result.stderr.contains("unrecognized arguments: --bogus"),
        "{}",
        result.stderr
    );
    let result = run_cli(&store, &["list", "alpha", "extra"]);
    assert_eq!(result.status, 2);
    assert!(
        result.stderr.contains("unrecognized arguments: extra"),
        "{}",
        result.stderr
    );
}

// WS-A45: an unknown command word is refused by the top level
// parser as an invalid choice, at exit 2 under the main usage,
// before the store is ever opened.
#[test]
fn cli_refuses_an_unknown_command_as_an_invalid_choice() {
    let base = temp_dir("cli-choice");
    let store = base.join("store");
    let output = Command::new(env!("CARGO_BIN_EXE_wayside"))
        .arg("--store")
        .arg(&store)
        .arg("bogus")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(output.status.code().unwrap_or(-1), 2, "{stderr}");
    assert!(stderr.starts_with("usage: wayside"), "{stderr}");
    assert!(
        stderr.contains("argument command: invalid choice: 'bogus'"),
        "{stderr}"
    );
    assert!(!store.exists());
}

// WS-A45: the required arguments are reported as one list, in
// grammar order, positionals and options together: a
// subcommand missing its required option, a subcommand missing
// a positional and an option, and the top level missing the
// store option each draw their own list at exit 2.
#[test]
fn cli_reports_the_arguments_a_command_requires() {
    let base = temp_dir("cli-required");
    let store = base.join("store");
    let result = run_cli(&store, &["checkpoint", "alpha"]);
    assert_eq!(result.status, 2);
    assert!(
        result.stderr.contains("usage: wayside checkpoint"),
        "{}",
        result.stderr
    );
    assert!(
        result
            .stderr
            .contains("the following arguments are required: --state"),
        "{}",
        result.stderr
    );
    let result = run_cli(&store, &["restore", "alpha"]);
    assert_eq!(result.status, 2);
    assert!(
        result
            .stderr
            .contains("the following arguments are required: sequence, --target"),
        "{}",
        result.stderr
    );
    let output = Command::new(env!("CARGO_BIN_EXE_wayside"))
        .args(["list", "alpha"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(output.status.code().unwrap_or(-1), 2, "{stderr}");
    assert!(
        stderr.contains("the following arguments are required: --store"),
        "{stderr}"
    );
}

// WS-A45: an option left without a value is refused where it
// stands. The end of the command line is one shape, and an option
// like token in the value's place is the same shape, because a
// value that looks like an option is never taken as the value.
#[test]
fn cli_refuses_an_option_left_without_a_value() {
    let base = temp_dir("cli-no-value");
    let store = base.join("store");
    let result = run_cli(&store, &["checkpoint", "alpha", "--state"]);
    assert_eq!(result.status, 2);
    assert!(
        result
            .stderr
            .contains("argument --state: expected one argument"),
        "{}",
        result.stderr
    );
    let result = run_cli(&store, &["checkpoint", "alpha", "--state", "--memory"]);
    assert_eq!(result.status, 2);
    assert!(
        result
            .stderr
            .contains("argument --state: expected one argument"),
        "{}",
        result.stderr
    );
}

// WS-A45: help prints and exits 0. The top level help carries
// the main usage and the command list, and a subcommand's help
// carries that command's usage and options. Help is a parser
// success, not an error, and it runs before the store option
// is required. Both calls below supply no store option, so
// that claim is exercised rather than assumed.
#[test]
fn cli_help_prints_the_usage_and_exits_zero() {
    let output = Command::new(env!("CARGO_BIN_EXE_wayside"))
        .arg("--help")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert_eq!(output.status.code().unwrap_or(-1), 0, "{stdout}");
    // WS-S4: the usage line carries the --version flag and the
    // command list carries the maintenance commands, as the
    // mechanical consequence of the new surface standing in
    // the usage and help text.
    assert!(
        stdout.starts_with("usage: wayside [-h] [--version] --store STORE"),
        "{stdout}"
    );
    assert!(stdout.contains("--version"), "{stdout}");
    assert!(stdout.contains("gc"), "{stdout}");
    assert!(stdout.contains("prune"), "{stdout}");
    assert!(stdout.contains("sessions"), "{stdout}");
    assert!(
        stdout.contains("record a new checkpoint of a session"),
        "{stdout}"
    );
    let output = Command::new(env!("CARGO_BIN_EXE_wayside"))
        .args(["checkpoint", "--help"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert_eq!(output.status.code().unwrap_or(-1), 0, "{stdout}");
    assert!(
        stdout.contains("usage: wayside checkpoint [-h] --state STATE"),
        "{stdout}"
    );
    assert!(stdout.contains("--database PATH"), "{stdout}");
    // WS-S2: the checkpoint help carries the ingestion options
    // the slice adds, as the mechanical consequence of the new
    // surface standing in the usage and help text.
    assert!(stdout.contains("--from-env-file PATH"), "{stdout}");
    assert!(stdout.contains("--resume"), "{stdout}");
    // WS-S3: the checkpoint help carries the v3 options the
    // slice adds, as the mechanical consequence of the new
    // surface standing in the usage and help text.
    assert!(stdout.contains("--v3"), "{stdout}");
    assert!(stdout.contains("--ignore PATH"), "{stdout}");
    assert!(stdout.contains("--note TEXT"), "{stdout}");
    assert!(stdout.contains("--lease-epoch EPOCH"), "{stdout}");
    // WS-S4: the checkpoint help carries the --json flag the
    // slice adds, as the same mechanical consequence.
    assert!(stdout.contains("--json"), "{stdout}");
    let output = Command::new(env!("CARGO_BIN_EXE_wayside"))
        .args(["restore", "--help"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert_eq!(output.status.code().unwrap_or(-1), 0, "{stdout}");
    assert!(stdout.contains("--env-out PATH"), "{stdout}");
    assert!(stdout.contains("--memory-out PATH"), "{stdout}");
}

// WS-S2: restore help carries the overwrite options by name,
// so a reader of the help alone can find the flagged path and
// its preserved paths without reading the contract.
#[test]
fn cli_restore_help_carries_the_overwrite_options() {
    let output = Command::new(env!("CARGO_BIN_EXE_wayside"))
        .args(["restore", "--help"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert_eq!(output.status.code().unwrap_or(-1), 0, "{stdout}");
    assert!(
        stdout.contains("usage: wayside restore [-h] --target TARGET [--overwrite]"),
        "{stdout}"
    );
    assert!(stdout.contains("--overwrite"), "{stdout}");
    assert!(stdout.contains("--preserve PATH"), "{stdout}");
    let output = Command::new(env!("CARGO_BIN_EXE_wayside"))
        .args(["rewind", "--help"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert_eq!(output.status.code().unwrap_or(-1), 0, "{stdout}");
    assert!(stdout.contains("--overwrite"), "{stdout}");
    assert!(stdout.contains("--preserve PATH"), "{stdout}");
}

// WS-A45: the double dash ends option parsing. A token after
// it that looks like an option is taken as the positional it
// stands in for, so the refusal that answers is the library's
// name refusal at the error prefix, not the parser's
// unrecognized arguments report.
#[test]
fn cli_double_dash_ends_option_parsing() {
    let base = temp_dir("cli-separator");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let result = run_cli(&store, &["list", "--", "-weird"]);
    assert_eq!(result.status, 2);
    assert!(result.stderr.starts_with("error:"), "{}", result.stderr);
    assert!(
        result.stderr.contains("invalid session id '-weird'"),
        "{}",
        result.stderr
    );
    assert!(
        !result.stderr.contains("unrecognized arguments"),
        "{}",
        result.stderr
    );
}

// WS-A49: the double dash is the separator at the top level
// too. Standing before the subcommand, it ends top level
// option parsing, and the next token is the command whatever
// it looks like, as argparse gives it. On the code this pin
// was written against, the separator landed in the extras and
// the invocation was refused as unrecognized arguments.
#[test]
fn cli_double_dash_before_the_command_still_runs_it() {
    let base = temp_dir("cli-top-separator");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_wayside"))
        .arg("--store")
        .arg(&store)
        .arg("--")
        .arg("list")
        .arg("alpha")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert_eq!(output.status.code().unwrap_or(-1), 0, "{stdout}");
    assert!(stdout.starts_with("1 "), "{stdout}");
}

// WS-A49: an option like token after the top level separator
// is taken as the command and refused as an invalid choice,
// the refusal argparse gives. On the code this pin was written
// against, the token landed in the extras, no command was ever
// taken, and the report named the required arguments instead.
#[test]
fn cli_token_after_the_top_level_separator_is_the_command() {
    let base = temp_dir("cli-top-separator-choice");
    let store = base.join("store");
    let output = Command::new(env!("CARGO_BIN_EXE_wayside"))
        .arg("--store")
        .arg(&store)
        .arg("--")
        .arg("--bogus")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(output.status.code().unwrap_or(-1), 2, "{stderr}");
    assert!(
        stderr.contains("argument command: invalid choice: '--bogus'"),
        "{stderr}"
    );
}

// WS-A45 with WS-A26: the help texts print through the same
// checked writer as command output, so a help print pointed at
// an unwritable output draws the same output refusal at exit 1
// as a failed show or list print. Scoped to Linux in WS-S1
// because run_cli_stdout_full opens /dev/full, while portable
// Unix closed-pipe pins below cover macOS and Linux (WS-25).
#[cfg(target_os = "linux")]
#[test]
fn cli_help_fails_when_its_output_cannot_be_written() {
    let base = temp_dir("cli-help-full");
    let store = base.join("store");
    let result = run_cli_stdout_full(&store, &["--help"]);
    assert_eq!(result.status, 1, "{}", result.stderr);
    assert!(
        result
            .stderr
            .contains("error: the command output cannot be written"),
        "{}",
        result.stderr
    );
    let result = run_cli_stdout_full(&store, &["checkpoint", "--help"]);
    assert_eq!(result.status, 1, "{}", result.stderr);
    assert!(
        result
            .stderr
            .contains("error: the command output cannot be written"),
        "{}",
        result.stderr
    );
}

// WS-A68: the bare short help form. The pins above drive the
// long form alone and WS-A63's pins drive the equals forms
// of the long name, but the bare -h travels its own equality
// arm at each parser level, distinct from the resolve_long
// path the long form takes: dispatch's arm at the top level
// and parse_sub's arm inside a subcommand. Each pin below
// answers the plausible wrong form of a repair at its own
// level, the short form dropped from that level's help arm,
// which would send the token to that level's extras
// collection and draw the unrecognized arguments refusal at
// exit 2 with no help text on stdout.

#[test]
fn cli_short_help_prints_the_usage_and_exits_zero_at_the_top_level() {
    let output = Command::new(env!("CARGO_BIN_EXE_wayside"))
        .arg("-h")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert_eq!(output.status.code().unwrap_or(-1), 0, "{stdout}");
    // WS-S4: the usage line carries the --version flag, as in
    // the long help pin above.
    assert!(
        stdout.starts_with("usage: wayside [-h] [--version] --store STORE"),
        "{stdout}"
    );
    assert!(
        stdout.contains("record a new checkpoint of a session"),
        "{stdout}"
    );
}

#[test]
fn cli_short_help_prints_the_usage_and_exits_zero_in_a_subcommand() {
    let output = Command::new(env!("CARGO_BIN_EXE_wayside"))
        .args(["checkpoint", "-h"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert_eq!(output.status.code().unwrap_or(-1), 0, "{stdout}");
    assert!(
        stdout.contains("usage: wayside checkpoint [-h] --state STATE"),
        "{stdout}"
    );
}

// WS-A54: the fork and rewind arms of the command line, driven
// end to end. The library's fork and rewind stand pinned at the
// library surface, and these pins hold the arms' own work, the
// positionals in their slots, the sequence read from the second
// of them, and the lines the arms print. The fork pin forks
// checkpoint 2 of two and the rewind pin rewinds to checkpoint
// 2 of three, so an arm that ignored the sequence slot and
// always took checkpoint 1 fails both.

#[test]
fn cli_fork_copies_a_checkpoint_and_prints_its_line() {
    let base = temp_dir("cli-fork");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"fork one")]);
    let recorded = run_cli(
        &store,
        &["checkpoint", "alpha", "--state", state.to_str().unwrap()],
    );
    assert_eq!(recorded.status, 0, "{}", recorded.stderr);
    std::fs::write(state.join("a.txt"), b"fork two").unwrap();
    let recorded = run_cli(
        &store,
        &["checkpoint", "alpha", "--state", state.to_str().unwrap()],
    );
    assert_eq!(recorded.status, 0, "{}", recorded.stderr);
    let forked = run_cli(&store, &["fork", "alpha", "2", "beta"]);
    assert_eq!(forked.status, 0, "{}", forked.stderr);
    assert_eq!(
        forked.stdout,
        "forked session alpha checkpoint 2 to session beta checkpoint 1\n"
    );
    let target = base.join("target");
    let restored = run_cli(
        &store,
        &["restore", "beta", "1", "--target", target.to_str().unwrap()],
    );
    assert_eq!(restored.status, 0, "{}", restored.stderr);
    assert_eq!(std::fs::read(target.join("a.txt")).unwrap(), b"fork two");
}

#[test]
fn cli_rewind_restores_an_earlier_checkpoint_and_prints_its_line() {
    let base = temp_dir("cli-rewind");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"version one")]);
    let recorded = run_cli(
        &store,
        &["checkpoint", "alpha", "--state", state.to_str().unwrap()],
    );
    assert_eq!(recorded.status, 0, "{}", recorded.stderr);
    std::fs::write(state.join("a.txt"), b"version two").unwrap();
    let recorded = run_cli(
        &store,
        &["checkpoint", "alpha", "--state", state.to_str().unwrap()],
    );
    assert_eq!(recorded.status, 0, "{}", recorded.stderr);
    std::fs::write(state.join("a.txt"), b"version three").unwrap();
    let recorded = run_cli(
        &store,
        &["checkpoint", "alpha", "--state", state.to_str().unwrap()],
    );
    assert_eq!(recorded.status, 0, "{}", recorded.stderr);
    let target = base.join("target");
    let rewound = run_cli(
        &store,
        &["rewind", "alpha", "2", "--target", target.to_str().unwrap()],
    );
    assert_eq!(rewound.status, 0, "{}", rewound.stderr);
    assert_eq!(
        rewound.stdout,
        format!(
            "rewound session alpha to checkpoint 2 at {}\n",
            target.display()
        )
    );
    assert_eq!(std::fs::read(target.join("a.txt")).unwrap(), b"version two");
}

// WS-A54: an env pair carrying no equals sign is refused by the
// command line's own pair reading, before the library is called
// and before the store is created, at the plain refusal exit.

#[test]
fn cli_refuses_an_env_pair_without_an_equals_sign() {
    let base = temp_dir("cli-env-pair");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let result = run_cli(
        &store,
        &[
            "checkpoint",
            "alpha",
            "--state",
            state.to_str().unwrap(),
            "--env",
            "NOEQUALS",
        ],
    );
    assert_eq!(result.status, 1);
    assert!(result.stderr.starts_with("error:"), "{}", result.stderr);
    assert!(
        result
            .stderr
            .contains("invalid env pair 'NOEQUALS', use KEY=VALUE"),
        "{}",
        result.stderr
    );
    assert!(!store.exists());
}

#[test]
fn checkpoint_fails_when_a_state_subdirectory_cannot_be_listed() {
    let base = temp_dir("walk-sub-blocked");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("sub/inner.txt", b"inner"), ("top.txt", b"top")],
    );
    let blocked = state.join("sub");
    let reader = StateTreeReader::failing_at(&blocked);
    let error = expect_error(checkpoint_with_reader(
        &store, "alpha", &state, None, b"", &reader,
    ));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error
            .message()
            .contains(&blocked.to_string_lossy().into_owned()),
        "{}",
        error.message()
    );
    assert!(
        error.message().contains("cannot be listed"),
        "{}",
        error.message()
    );
    assert!(!checkpoint_dir(&store, "alpha", 1).exists());
}

#[test]
fn checkpoint_fails_when_the_state_directory_cannot_be_listed() {
    let base = temp_dir("walk-root-blocked");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("top.txt", b"top")]);
    let blocked = state.clone();
    let reader = StateTreeReader::failing_at(&blocked);
    let error = expect_error(checkpoint_with_reader(
        &store, "alpha", &state, None, b"", &reader,
    ));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error
            .message()
            .contains(&blocked.to_string_lossy().into_owned()),
        "{}",
        error.message()
    );
    assert!(
        error.message().contains("cannot be listed"),
        "{}",
        error.message()
    );
    assert!(!checkpoint_dir(&store, "alpha", 1).exists());
}

/// WS-A27: a state tree holding a name that is not valid
/// UTF-8 is refused at the walk. On the code this pin was
/// written against, the name was recorded under its lossy
/// rendering and restored under that rendering, silently.
/// Guarded in WS-S1 for macOS APFS, which rejects raw non
/// UTF-8 filenames at creation with EILSEQ (WS-25).
#[cfg(unix)]
#[test]
fn checkpoint_refuses_a_state_file_whose_name_is_not_valid_utf8() {
    use std::os::unix::ffi::OsStringExt;

    let base = temp_dir("walk-non-utf8-file");
    let store = base.join("store");
    let state = base.join("state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(state.join("plain.txt"), b"plain").unwrap();
    let bad = std::ffi::OsString::from_vec(b"bad-\xff.txt".to_vec());
    if let Err(err) = std::fs::write(state.join(bad), b"bad bytes") {
        if common::non_utf8_filename_unsupported(&err) {
            return;
        }
        panic!("unexpected write failure: {err}");
    }
    let error = expect_error(checkpoint(&store, "alpha", &state, None, b""));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error.message().contains("not valid UTF-8"),
        "{}",
        error.message()
    );
    assert!(!checkpoint_dir(&store, "alpha", 1).exists());
    // The refusal consumed no sequence: the next clean
    // checkpoint of the session takes sequence 1.
    let clean = make_state(&base.join("clean"), &[("a.txt", b"a")]);
    let manifest = checkpoint(&store, "alpha", &clean, None, b"").unwrap();
    assert_eq!(manifest.sequence, 1);
}

/// WS-A27: the directory shape of the same refusal. On the
/// code this pin was written against, the directory's name
/// was recorded under its lossy rendering and its payload
/// restored under that rendering. Guarded in WS-S1 for macOS
/// APFS, which rejects raw non UTF-8 directory names at
/// creation with EILSEQ (WS-25).
#[cfg(unix)]
#[test]
fn checkpoint_refuses_a_state_directory_whose_name_is_not_valid_utf8() {
    use std::os::unix::ffi::OsStringExt;

    let base = temp_dir("walk-non-utf8-dir");
    let store = base.join("store");
    let state = base.join("state");
    std::fs::create_dir_all(&state).unwrap();
    let dir = state.join(std::ffi::OsString::from_vec(b"bad-\xfe".to_vec()));
    if let Err(err) = std::fs::create_dir_all(&dir) {
        if common::non_utf8_filename_unsupported(&err) {
            return;
        }
        panic!("unexpected create_dir_all failure: {err}");
    }
    std::fs::write(dir.join("inner.txt"), b"inner").unwrap();
    let error = expect_error(checkpoint(&store, "alpha", &state, None, b""));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error.message().contains("not valid UTF-8"),
        "{}",
        error.message()
    );
    assert!(!checkpoint_dir(&store, "alpha", 1).exists());
}

// Scoped to Unix in WS-S1 because the test stages a Unix symlink
// via std::os::unix::fs::symlink (WS-25).
#[cfg(unix)]
#[test]
fn cli_memory_symlink_is_refused_with_its_own_message() {
    let base = temp_dir("cli-memory-link");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let real = base.join("memory.txt");
    std::fs::write(&real, b"memory").unwrap();
    let link = base.join("memory-link.txt");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let result = run_cli(
        &store,
        &[
            "checkpoint",
            "alpha",
            "--state",
            state.to_str().unwrap(),
            "--memory",
            link.to_str().unwrap(),
        ],
    );
    assert_eq!(result.status, 1);
    assert!(result.stderr.starts_with("error:"), "{}", result.stderr);
    assert!(
        result.stderr.contains("is a symbolic link"),
        "{}",
        result.stderr
    );
    assert!(
        !result.stderr.contains("not a regular file"),
        "{}",
        result.stderr
    );
    assert!(!result.stderr.contains("Traceback"));
    assert!(!checkpoint_dir(&store, "alpha", 1).exists());
}

// The fixture equivalence tests and the manifest byte identity
// pin, reported separately from the translated count above,
// as the mayfly port reported its drive battery separately.
// Each fixture store was written by the Python implementation
// and frozen with its recorded truths under tests/fixtures.

fn fixture_case(name: &str, sessions: &[(&str, &[i64])], grow_session: &str, next_sequence: i64) {
    let fixture = fixture_root(name);
    let base = temp_dir(&format!("fixture-{name}"));
    let store = base.join("store");
    copy_tree(&fixture.join("store"), &store);

    // The frozen store matches its recorded inventory.
    let inventory = std::fs::read_to_string(fixture.join("inventory.sha256")).unwrap();
    for line in inventory.lines() {
        let mut parts = line.splitn(3, "  ");
        let hash = parts.next().unwrap();
        let size: usize = parts.next().unwrap().parse().unwrap();
        let rel = parts.next().unwrap();
        let bytes = std::fs::read(store.join(rel)).unwrap();
        assert_eq!(bytes.len(), size, "{name} inventory size for {rel}");
        assert_eq!(sha256_hex(&bytes), hash, "{name} inventory hash for {rel}");
    }

    for (session, sequences) in sessions {
        let listed = run_cli(&store, &["list", session]);
        assert_eq!(listed.status, 0, "{}", listed.stderr);
        let expected_list =
            std::fs::read_to_string(fixture.join(format!("expected-list-{session}.txt"))).unwrap();
        assert_eq!(listed.stdout, expected_list, "{name} list for {session}");
        for sequence in *sequences {
            let shown = run_cli(&store, &["show", session, &sequence.to_string()]);
            assert_eq!(shown.status, 0, "{}", shown.stderr);
            let expected_show = std::fs::read_to_string(
                fixture.join(format!("expected-show-{session}-{sequence}.txt")),
            )
            .unwrap();
            assert_eq!(
                shown.stdout, expected_show,
                "{name} show for {session} {sequence}"
            );
            let target = base.join(format!("restore-{session}-{sequence}"));
            let restored = run_cli(
                &store,
                &[
                    "restore",
                    session,
                    &sequence.to_string(),
                    "--target",
                    target.to_str().unwrap(),
                ],
            );
            assert_eq!(restored.status, 0, "{}", restored.stderr);
            let expected_tree = tree_bytes(
                &fixture
                    .join("expected-restore")
                    .join(format!("{session}-{sequence}")),
            );
            assert_eq!(
                tree_bytes(&target),
                expected_tree,
                "{name} restore tree for {session} {sequence}"
            );
        }
    }

    // A checkpoint the Rust code writes into a copy of the
    // frozen store takes the next sequence and reads back.
    let state = make_state(&base.join("fresh-state"), &[("fresh.txt", b"fresh")]);
    let manifest = checkpoint(&store, grow_session, &state, None, b"").unwrap();
    assert_eq!(manifest.sequence, next_sequence);
    let read_back = show(&store, grow_session, next_sequence).unwrap();
    assert_eq!(read_back, manifest);
}

#[test]
fn fixture_single_small_tree() {
    fixture_case("single-small-tree", &[("alpha", &[1])], "alpha", 2);
}

#[test]
fn fixture_sequence_of_three() {
    fixture_case("sequence-of-three", &[("alpha", &[1, 2, 3])], "alpha", 4);
}

#[test]
fn fixture_forked_session() {
    fixture_case(
        "forked-session",
        &[("alpha", &[1, 2]), ("beta", &[1])],
        "alpha",
        3,
    );
}

#[test]
fn fixture_env_and_memory() {
    fixture_case("env-and-memory", &[("alpha", &[1])], "alpha", 2);
}

#[test]
fn fixture_nested_and_empty() {
    fixture_case("nested-and-empty", &[("alpha", &[1])], "alpha", 2);
}

#[test]
fn manifest_bytes_match_the_python_layout_for_non_ascii_content() {
    let base = temp_dir("byte-identity");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("café.txt", "café bytes".as_bytes())],
    );
    let env = env_of(&[("ACCENT", "café")]);
    let manifest = checkpoint(&store, "alpha", &state, Some(&env), b"").unwrap();
    let stored = std::fs::read_to_string(manifest_path(&store, "alpha", 1)).unwrap();
    let payload_sha = sha256_hex("café bytes".as_bytes());
    let payload_size = "café bytes".len();
    let expected = format!(
        "{{\n  \"created_at\": \"{}\",\n  \"env\": {{\n    \"ACCENT\": \"caf\\u00e9\"\n  }},\n  \"files\": [\n    {{\n      \"path\": \"caf\\u00e9.txt\",\n      \"sha256\": \"{payload_sha}\",\n      \"size\": {payload_size}\n    }}\n  ],\n  \"format\": \"wayside-checkpoint/1\",\n  \"memory\": {{\n    \"sha256\": \"{EMPTY_SHA256}\",\n    \"size\": 0\n  }},\n  \"sequence\": 1,\n  \"session\": \"alpha\"\n}}\n",
        manifest.created_at
    );
    assert_eq!(stored, expected);
    // The rendered show text is the stored text but for the
    // trailing newline both forms carry.
    assert_eq!(format!("{}\n", wayside::render_manifest(&manifest)), stored);
}

/// WS-A26: run the command line with its standard output
/// pointed at /dev/full, a device whose every write fails, so
/// an output failure is staged exactly, with no race against
/// a closing reader. Scoped to Linux in WS-S1 alongside
/// portable Unix closed-pipe helpers below (WS-25).
#[cfg(target_os = "linux")]
fn run_cli_stdout_full(store: &Path, args: &[&str]) -> CliOutput {
    use std::io::Read;

    let full = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_wayside"))
        .arg("--store")
        .arg(store)
        .args(args)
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
    CliOutput {
        status: status.code().unwrap_or(-1),
        stdout: String::new(),
        stderr,
    }
}

/// WS-A26: a command whose result cannot be printed fails
/// with a typed error, never a panic. On the code this pin
/// was written against, the show print panicked on the failed
/// write: the process died at exit 101 with a panic line on
/// stderr, for a command whose work had already succeeded.
/// Scoped to Linux in WS-S1 for /dev/full alongside the
/// portable Unix closed-pipe pin below (WS-25).
#[cfg(target_os = "linux")]
#[test]
fn cli_show_with_an_unwritable_output_fails_with_a_typed_error() {
    let base = temp_dir("cli-full-show");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let shown = run_cli_stdout_full(&store, &["show", "alpha", "1"]);
    assert_eq!(shown.status, 1, "{}", shown.stderr);
    assert!(shown.stderr.starts_with("error: "), "{}", shown.stderr);
    assert!(
        shown.stderr.contains("cannot be written"),
        "{}",
        shown.stderr
    );
    assert!(!shown.stderr.contains("panicked"), "{}", shown.stderr);
}

/// WS-A26: the list loop's prints fail the same typed way,
/// the whole listing assembled before the one checked write.
/// Scoped to Linux in WS-S1 for /dev/full alongside the
/// portable Unix closed-pipe pin below (WS-25).
#[cfg(target_os = "linux")]
#[test]
fn cli_list_with_an_unwritable_output_fails_with_a_typed_error() {
    let base = temp_dir("cli-full-list");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let listed = run_cli_stdout_full(&store, &["list", "alpha"]);
    assert_eq!(listed.status, 1, "{}", listed.stderr);
    assert!(listed.stderr.starts_with("error: "), "{}", listed.stderr);
    assert!(
        listed.stderr.contains("cannot be written"),
        "{}",
        listed.stderr
    );
    assert!(!listed.stderr.contains("panicked"), "{}", listed.stderr);
}

/// Run the command line with both standard streams
/// redirected to /dev/full and return the exit status.
/// Scoped to Linux in WS-S1 alongside the portable Unix
/// closed-pipe pin below (WS-25).
#[cfg(target_os = "linux")]
fn run_cli_both_full(args: &[&str]) -> i32 {
    use std::process::Stdio;

    let out_full = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let err_full = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_wayside"))
        .args(args)
        .stdout(Stdio::from(out_full))
        .stderr(Stdio::from(err_full))
        .spawn()
        .unwrap();
    child.wait().unwrap().code().unwrap_or(-1)
}

/// WS-A26, the both streams shape: with stderr also
/// unwritable, the error line cannot be written at all,
/// and the typed exit code still carries the failure. On
/// the code this pin was written against, eprintln!
/// panicked on the failed stderr write and the command
/// exited 101. Scoped to Linux in WS-S1 for /dev/full
/// alongside the portable Unix closed-pipe pin below (WS-25).
#[cfg(target_os = "linux")]
#[test]
fn cli_show_with_both_streams_unwritable_keeps_the_typed_exit() {
    let base = temp_dir("cli-both-full");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let status = run_cli_both_full(&["--store", store.to_str().unwrap(), "show", "alpha", "1"]);
    assert_eq!(status, 1);
}

#[cfg(unix)]
fn run_cli_stdout_closed_pipe(store: &Path, args: &[&str]) -> CliOutput {
    let mut child = Command::new(env!("CARGO_BIN_EXE_wayside"))
        .arg("--store")
        .arg(store)
        .args(args)
        .stdout(common::closed_pipe_stdio())
        .stderr(Stdio::piped())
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
    CliOutput {
        status: status.code().unwrap_or(-1),
        stdout: String::new(),
        stderr,
    }
}

/// WS-25 portable Unix unwritable-stdout pin: writing CLI
/// output to a pipe whose read end is closed fails with
/// EPIPE on macOS and Linux alike, and show, list, and help
/// report a clean typed error at exit 1 with no panic.
#[cfg(unix)]
#[test]
fn cli_show_and_list_and_help_with_closed_pipe_stdout_fail_with_typed_error() {
    let base = temp_dir("cli-epipe-out");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();

    for call in [
        &["show", "alpha", "1"][..],
        &["list", "alpha"][..],
        &["--help"][..],
        &["checkpoint", "--help"][..],
    ] {
        let out = run_cli_stdout_closed_pipe(&store, call);
        assert_eq!(out.status, 1, "{call:?}: {}", out.stderr);
        assert!(
            out.stderr.starts_with("error: "),
            "{call:?}: {}",
            out.stderr
        );
        assert!(
            out.stderr.contains("cannot be written"),
            "{call:?}: {}",
            out.stderr
        );
        assert!(!out.stderr.contains("panicked"), "{call:?}: {}", out.stderr);
    }
}

#[cfg(unix)]
#[test]
fn cli_show_with_both_streams_closed_pipes_keeps_the_typed_exit() {
    let base = temp_dir("cli-epipe-both");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_wayside"))
        .args(["--store", store.to_str().unwrap(), "show", "alpha", "1"])
        .stdout(common::closed_pipe_stdio())
        .stderr(common::closed_pipe_stdio())
        .status()
        .unwrap()
        .code()
        .unwrap_or(-1);
    assert_eq!(status, 1);
}

// WS-A33, the backslash name refusals at the state walk.

/// WS-A33: a file name carrying a backslash is refused at
/// the walk, because no recorded path may carry one and the
/// walk's rendering would record the file under the nested
/// path its name renders to. On the code this pin was
/// written against, the checkpoint succeeded and recorded
/// the file under that rendered path.
#[cfg(unix)]
#[test]
fn checkpoint_refuses_a_file_name_carrying_a_backslash() {
    use std::os::unix::ffi::OsStrExt;

    let base = temp_dir("backslash-file");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("plain.txt", b"plain")]);
    std::fs::write(
        state.join(std::ffi::OsStr::from_bytes(b"x\\y")),
        b"backslash bytes",
    )
    .unwrap();
    let error = expect_error(checkpoint(&store, "alpha", &state, None, b""));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert_eq!(error.exit_code(), 1);
    assert!(
        error.message().contains("carries a backslash at x/y"),
        "{}",
        error.message()
    );
    assert!(
        error
            .message()
            .contains("the state directory holds an entry whose name carries"),
        "{}",
        error.message()
    );
    assert!(
        error
            .message()
            .contains("which a checkpoint does not record"),
        "{}",
        error.message()
    );
    assert!(!checkpoint_dir(&store, "alpha", 1).exists());
    let clean = make_state(&base.join("clean"), &[("a.txt", b"a")]);
    let manifest = checkpoint(&store, "alpha", &clean, None, b"").unwrap();
    assert_eq!(manifest.sequence, 1);
}

/// WS-A33: a directory name carrying a backslash is
/// refused the same way, before the walk descends into
/// it. On the code this pin was written against, the
/// checkpoint succeeded and recorded the directory's
/// contents under the rendered path.
#[cfg(unix)]
#[test]
fn checkpoint_refuses_a_directory_name_carrying_a_backslash() {
    use std::os::unix::ffi::OsStrExt;

    let base = temp_dir("backslash-dir");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("plain.txt", b"plain")]);
    let dir = state.join(std::ffi::OsStr::from_bytes(b"x\\y"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("inner.txt"), b"inner").unwrap();
    let error = expect_error(checkpoint(&store, "alpha", &state, None, b""));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert_eq!(error.exit_code(), 1);
    assert!(
        error.message().contains("carries a backslash at x/y"),
        "{}",
        error.message()
    );
    assert!(
        error
            .message()
            .contains("the state directory holds an entry whose name carries"),
        "{}",
        error.message()
    );
    assert!(
        error
            .message()
            .contains("which a checkpoint does not record"),
        "{}",
        error.message()
    );
    assert!(!checkpoint_dir(&store, "alpha", 1).exists());
    let clean = make_state(&base.join("clean"), &[("a.txt", b"a")]);
    let manifest = checkpoint(&store, "alpha", &clean, None, b"").unwrap();
    assert_eq!(manifest.sequence, 1);
}

/// WS-A33, the collision shape: a backslash name standing
/// beside the nested path it renders to is refused. On
/// the code this pin was written against, the checkpoint
/// succeeded, both payloads were published to the one
/// recorded path, and the manifest repeated the path, so
/// every later read refused the checkpoint as corrupt.
#[cfg(unix)]
#[test]
fn checkpoint_refuses_a_backslash_name_colliding_with_a_nested_path() {
    use std::os::unix::ffi::OsStrExt;

    let base = temp_dir("backslash-collision");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("x/y", b"nested bytes")]);
    std::fs::write(
        state.join(std::ffi::OsStr::from_bytes(b"x\\y")),
        b"backslash bytes",
    )
    .unwrap();
    let error = expect_error(checkpoint(&store, "alpha", &state, None, b""));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert_eq!(error.exit_code(), 1);
    assert!(
        error.message().contains("carries a backslash at x/y"),
        "{}",
        error.message()
    );
    assert!(
        error
            .message()
            .contains("the state directory holds an entry whose name carries"),
        "{}",
        error.message()
    );
    assert!(
        error
            .message()
            .contains("which a checkpoint does not record"),
        "{}",
        error.message()
    );
    assert!(!checkpoint_dir(&store, "alpha", 1).exists());
    let clean = make_state(&base.join("clean"), &[("a.txt", b"a")]);
    let manifest = checkpoint(&store, "alpha", &clean, None, b"").unwrap();
    assert_eq!(manifest.sequence, 1);
}
// WS-A44, the C1 control characters in py_repr's rendering.

/// WS-A44: py_repr renders the C1 control characters as hex
/// escapes, as its doc promises for every control character.
/// On the code this pin was written against, the escape arm
/// covered the C0 range and DEL only, so U+0085 stood in the
/// rendered text as the raw control character.
#[test]
fn py_repr_escapes_the_c1_control_characters() {
    assert_eq!(wayside::py_repr("a\u{85}b"), "'a\\x85b'");
    assert_eq!(wayside::py_repr("\u{80}\u{9f}"), "'\\x80\\x9f'");
}

/// WS-A44: a session id carrying a C1 control character is
/// refused with the character escaped in the message, never
/// raw. On the code this pin was written against, the
/// InvalidName message carried the raw U+0085 byte.
#[test]
fn session_id_carrying_a_c1_control_is_refused_with_the_escape_in_the_message() {
    let base = temp_dir("c1-session-id");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let error = expect_error(checkpoint(&store, "bad\u{85}id", &state, None, b""));
    assert!(matches!(error, Error::InvalidName(_)), "{error:?}");
    assert!(error.message().contains("\\x85"), "{}", error.message());
    assert!(
        !error
            .message()
            .chars()
            .any(|c| ('\u{80}'..='\u{9f}').contains(&c)),
        "{}",
        error.message()
    );
}

// WS-A63: the help flag in the equals form. The help flag
// takes no argument, so a value riding on the token in the
// equals form is refused at exit 2 with the reference
// parser's ignored explicit argument message, at the top
// level and in a subcommand alike, through the exact name
// and through an unambiguous prefix. On the code this pin
// was written against, both levels discarded the value and
// printed the help text at exit 0. A repair refusing the
// shape at only one level fails the other pin, and a repair
// refusing every equals form fails WS-A45's equals pins.

#[test]
fn cli_help_flag_with_an_equals_value_is_refused_at_the_top_level() {
    let base = temp_dir("cli-help-equals-top");
    let store = base.join("store");
    // Without the store option: help is a parser matter and
    // runs before the store is required, so the refusal
    // answers here too.
    let output = Command::new(env!("CARGO_BIN_EXE_wayside"))
        .arg("--help=x")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(output.status.code().unwrap_or(-1), 2, "{stderr}");
    assert!(stderr.starts_with("usage: wayside"), "{stderr}");
    assert!(
        stderr.contains("argument -h/--help: ignored explicit argument 'x'"),
        "{stderr}"
    );
    // With the store option standing, the exact name and an
    // unambiguous prefix refuse the same way, and an empty
    // value names the empty string.
    for (token, rendered) in [("--help=x", "'x'"), ("--hel=x", "'x'"), ("--help=", "''")] {
        let output = Command::new(env!("CARGO_BIN_EXE_wayside"))
            .arg("--store")
            .arg(&store)
            .arg(token)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        assert_eq!(output.status.code().unwrap_or(-1), 2, "{token}: {stderr}");
        assert!(stderr.starts_with("usage: wayside"), "{token}: {stderr}");
        let message = format!("argument -h/--help: ignored explicit argument {rendered}");
        assert!(stderr.contains(&message), "{token}: {stderr}");
        assert!(output.stdout.is_empty(), "{token}: help printed");
    }
    assert!(!store.exists());
}

#[test]
fn cli_help_flag_with_an_equals_value_is_refused_in_a_subcommand() {
    let base = temp_dir("cli-help-equals-sub");
    let store = base.join("store");
    for (command, usage) in [
        ("list", "usage: wayside list"),
        ("checkpoint", "usage: wayside checkpoint"),
    ] {
        let result = run_cli(&store, &[command, "--help=x"]);
        assert_eq!(result.status, 2, "{command}: {}", result.stderr);
        assert!(
            result.stderr.contains(usage),
            "{command}: {}",
            result.stderr
        );
        assert!(
            result
                .stderr
                .contains("argument -h/--help: ignored explicit argument 'x'"),
            "{command}: {}",
            result.stderr
        );
        assert!(result.stdout.is_empty(), "{command}: help printed");
    }
    assert!(!store.exists());
}

// WS-A66: the forked_from session judgement stated once. A
// recorded fork session draws the one corrupt refusal naming
// it not a safe session id in two shapes, a value that is not
// text and a text that fails the session id rule, and the two
// pins below stage one shape each by editing a forked
// checkpoint's manifest in place. Each pin answers a plausible
// wrong form of a repair at this seat. A validator that checks
// only that the value is text loads the first manifest, and a
// validator that applies the session rule to text alone and
// passes any other value through loads the second. Both pins
// pass on the standing code, whose two step form refuses each
// shape with the same refusal.
#[test]
fn a_forked_manifest_naming_an_unsafe_fork_session_is_refused() {
    let base = temp_dir("fork-session-unsafe");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    fork(&store, "alpha", 1, "beta").unwrap();
    let manifest_path = checkpoint_dir(&store, "beta", 1).join("manifest.json");
    let text = std::fs::read_to_string(&manifest_path).unwrap();
    let edited = text.replace("\"session\": \"alpha\"", "\"session\": \"Bad Name\"");
    assert_ne!(edited, text);
    std::fs::write(&manifest_path, edited).unwrap();
    let error = expect_error(show(&store, "beta", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error
            .message()
            .contains("the forked_from session is not a safe session id"),
        "{error:?}"
    );
}

#[test]
fn a_forked_manifest_naming_a_non_text_fork_session_is_refused() {
    let base = temp_dir("fork-session-non-text");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    fork(&store, "alpha", 1, "beta").unwrap();
    let manifest_path = checkpoint_dir(&store, "beta", 1).join("manifest.json");
    let text = std::fs::read_to_string(&manifest_path).unwrap();
    let edited = text.replace("\"session\": \"alpha\"", "\"session\": 7");
    assert_ne!(edited, text);
    std::fs::write(&manifest_path, edited).unwrap();
    let error = expect_error(show(&store, "beta", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error
            .message()
            .contains("the forked_from session is not a safe session id"),
        "{error:?}"
    );
}

// WS-A70: the forked_from entry's sequence and field set
// judgements. WS-A66 pinned the entry's session judgement, and
// the pins below stage the entry's other two judgements by
// editing a forked checkpoint's manifest in place, the
// sequence set to 0, the sequence set to a string, and an
// extra key added to the entry, each drawn through show.
// Each pin answers a plausible wrong form of a repair at
// this seat: a sequence guard relaxed to admit 0 would name
// a checkpoint that cannot exist, a sequence arm that
// passes a wrongly typed value through would leave the
// entry's sequence unjudged, and a field set arm that
// admitted an extra key into the entry would break the
// strictness the whole manifest reader stands on.

#[test]
fn a_forked_manifest_with_a_zero_fork_sequence_is_refused() {
    let base = temp_dir("fork-sequence-zero");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    fork(&store, "alpha", 1, "beta").unwrap();
    let manifest_path = checkpoint_dir(&store, "beta", 1).join("manifest.json");
    let text = std::fs::read_to_string(&manifest_path).unwrap();
    let edited = text.replace(
        "\"sequence\": 1,\n    \"session\": \"alpha\"",
        "\"sequence\": 0,\n    \"session\": \"alpha\"",
    );
    assert_ne!(edited, text);
    std::fs::write(&manifest_path, edited).unwrap();
    let error = expect_error(show(&store, "beta", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error
            .message()
            .contains("the forked_from sequence is not a positive integer"),
        "{error:?}"
    );
}

#[test]
fn a_forked_manifest_with_a_non_integer_fork_sequence_is_refused() {
    let base = temp_dir("fork-sequence-text");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    fork(&store, "alpha", 1, "beta").unwrap();
    let manifest_path = checkpoint_dir(&store, "beta", 1).join("manifest.json");
    let text = std::fs::read_to_string(&manifest_path).unwrap();
    let edited = text.replace(
        "\"sequence\": 1,\n    \"session\": \"alpha\"",
        "\"sequence\": \"1\",\n    \"session\": \"alpha\"",
    );
    assert_ne!(edited, text);
    std::fs::write(&manifest_path, edited).unwrap();
    let error = expect_error(show(&store, "beta", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error
            .message()
            .contains("the forked_from sequence is not a positive integer"),
        "{error:?}"
    );
}

#[test]
fn a_forked_manifest_with_an_extra_forked_from_key_is_refused() {
    let base = temp_dir("fork-entry-extra-key");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    fork(&store, "alpha", 1, "beta").unwrap();
    let manifest_path = checkpoint_dir(&store, "beta", 1).join("manifest.json");
    let text = std::fs::read_to_string(&manifest_path).unwrap();
    let edited = text.replace(
        "\"forked_from\": {\n    \"sequence\": 1,",
        "\"forked_from\": {\n    \"extra\": 1,\n    \"sequence\": 1,",
    );
    assert_ne!(edited, text);
    std::fs::write(&manifest_path, edited).unwrap();
    let error = expect_error(show(&store, "beta", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error
            .message()
            .contains("the forked_from entry does not carry exactly session and sequence"),
        "{error:?}"
    );
}

// WS-25 (Slice WS-S1): Cross-platform path safety, case-insensitive
// reserved names, case-colliding target restore refusal, sequence
// slot symlink/file detection, and StoreLock O_NOFOLLOW + mid-flight
// unlink verification.

#[test]
fn path_predicates_cover_colons_drive_prefixes_devices_and_trailing_chars() {
    assert!(wayside::path_is_unsafe("C:/escaped"));
    assert!(wayside::path_is_unsafe("C:foo"));
    assert!(wayside::path_is_unsafe("sub/a:b"));
    assert!(!wayside::path_is_unsafe("sub/normal.txt"));

    for bad in [
        "CON",
        "con",
        "prn.txt",
        "Aux.tar.gz",
        "sub/nul",
        "COM1",
        "com9.log",
        "LPT1",
        "lpt9.dat",
        "NUL .txt",
        "trailing.",
        "trailing ",
        "dir./file.txt",
        "dir /file.txt",
    ] {
        assert!(wayside::path_has_windows_hazard(bad), "{bad}");
    }
    for good in [
        "console.txt",
        "COM0",
        "COM10",
        "LPT0",
        "LPT10",
        ".hidden",
        "sub/.gitkeep",
        "normal file.txt",
    ] {
        assert!(!wayside::path_has_windows_hazard(good), "{good}");
    }
}

#[test]
fn manifest_and_declarations_reject_colon_and_drive_prefix_paths() {
    let base = temp_dir("ws25-drive-prefix");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    std::fs::create_dir_all(state.join("empty")).unwrap();
    checkpoint(&store, "alpha", &state, None, b"").unwrap();

    for bad_path in ["C:/escaped", "C:foo", "sub/a:b"] {
        damage_manifest_json(&store, "alpha", 1, &|value| {
            value["files"][0]["path"] = serde_json::json!(bad_path);
        });
        let err = expect_error(show(&store, "alpha", 1));
        assert!(matches!(err, Error::Corrupt(_)), "{bad_path}: {err:?}");
        assert!(
            err.message().contains("not a safe relative path"),
            "{bad_path}: {}",
            err.message()
        );
        let target = base.join("target-files");
        let restore_err = expect_error(restore(&store, "alpha", 1, &target));
        assert!(
            matches!(restore_err, Error::Corrupt(_)),
            "{bad_path}: {restore_err:?}"
        );
        assert!(!target.exists());
    }

    // Restore valid files[0] and damage directories[0] with Windows drive-prefix paths.
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["files"][0]["path"] = serde_json::json!("a.txt");
    });
    assert_eq!(show(&store, "alpha", 1).unwrap().sequence, 1);

    for bad_dir in ["C:/escaped", "C:foo"] {
        damage_manifest_json(&store, "alpha", 1, &|value| {
            value["directories"][0] = serde_json::json!(bad_dir);
        });
        let err = expect_error(show(&store, "alpha", 1));
        assert!(matches!(err, Error::Corrupt(_)), "{bad_dir}: {err:?}");
        let target = base.join("target-dirs");
        let restore_err = expect_error(restore(&store, "alpha", 1, &target));
        assert!(
            matches!(restore_err, Error::Corrupt(_)),
            "{bad_dir}: {restore_err:?}"
        );
        assert!(!target.exists());
    }

    // Declared database path carrying ':' is refused before touching the store.
    let db_err = expect_error(wayside::checkpoint_with_databases(
        &base.join("db-store"),
        "alpha",
        &state,
        None,
        b"",
        &["C:/escaped".to_string()],
    ));
    assert!(matches!(db_err, Error::Wayside(_)), "{db_err:?}");
    assert!(!base.join("db-store").exists());
}

#[cfg(unix)]
#[test]
fn capture_rejects_a_state_entry_carrying_a_colon() {
    let base = temp_dir("ws25-state-colon");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("plain.txt", b"plain")]);
    if std::fs::write(state.join("a:b.txt"), b"colon").is_err() {
        return;
    }
    let err = expect_error(checkpoint(&store, "alpha", &state, None, b""));
    assert!(matches!(err, Error::Wayside(_)), "{err:?}");
    assert!(
        err.message().contains("carries a colon"),
        "{}",
        err.message()
    );
    assert!(!checkpoint_dir(&store, "alpha", 1).exists());
}

#[test]
fn reserved_names_are_refused_case_insensitively_at_capture_and_manifest_load() {
    let base = temp_dir("ws25-case-reserved");
    let store = base.join("store");

    // 1. State files named WAYSIDE.ENV or Wayside.Memory are refused at capture.
    for reserved in ["WAYSIDE.ENV", "Wayside.Memory"] {
        let state = make_state(&base.join(format!("file-{reserved}")), &[(reserved, b"x")]);
        let err = expect_error(checkpoint(&store, "alpha", &state, None, b""));
        assert!(matches!(err, Error::Wayside(_)), "{reserved}: {err:?}");
        assert!(
            err.message().contains("name restore writes"),
            "{reserved}: {}",
            err.message()
        );
    }

    // 2. Top-level state directories named WAYSIDE.ENV or Wayside.Memory are refused at capture.
    for reserved in ["WAYSIDE.ENV", "Wayside.Memory"] {
        let state = base.join(format!("dir-{reserved}"));
        std::fs::create_dir_all(state.join(reserved)).unwrap();
        let err = expect_error(checkpoint(&store, "alpha", &state, None, b""));
        assert!(matches!(err, Error::Wayside(_)), "{reserved}: {err:?}");
        assert!(
            err.message().contains("name restore writes"),
            "{reserved}: {}",
            err.message()
        );
    }

    // 3. Database declarations naming WAYSIDE.ENV or Wayside.Memory/app.db are refused before touching the store.
    let clean_state = make_state(&base.join("clean-db-state"), &[("plain.txt", b"plain")]);
    std::fs::create_dir_all(clean_state.join("empty")).unwrap();
    for bad_decl in ["WAYSIDE.ENV", "Wayside.Memory/app.db"] {
        let db_err = expect_error(wayside::checkpoint_with_databases(
            &base.join("reserved-db-store"),
            "alpha",
            &clean_state,
            None,
            b"",
            &[bad_decl.to_string()],
        ));
        assert!(
            matches!(db_err, Error::Wayside(_)),
            "{bad_decl}: {db_err:?}"
        );
        assert!(
            db_err.message().contains("restore writes"),
            "{bad_decl}: {}",
            db_err.message()
        );
        assert!(!base.join("reserved-db-store").exists());
    }

    // 4. Nested occurrences like nested/WAYSIDE.ENV remain legal.
    let nested = make_state(
        &base.join("nested-ok"),
        &[
            ("nested/WAYSIDE.ENV", b"ok env"),
            ("nested/Wayside.Memory", b"ok mem"),
        ],
    );
    std::fs::create_dir_all(nested.join("empty")).unwrap();
    let ok_manifest = checkpoint(&store, "alpha", &nested, None, b"").unwrap();
    assert_eq!(ok_manifest.sequence, 1);

    // 5. Manifest load and restore refuse WAYSIDE.ENV, Wayside.Memory, and WAYSIDE.ENV/sub.txt in files.
    for bad in ["WAYSIDE.ENV", "Wayside.Memory", "WAYSIDE.ENV/sub.txt"] {
        damage_manifest_json(&store, "alpha", 1, &|value| {
            value["files"][0]["path"] = serde_json::json!(bad);
        });
        let err = expect_error(show(&store, "alpha", 1));
        assert!(matches!(err, Error::Corrupt(_)), "{bad}: {err:?}");
        let target = base.join("target-reserved-files");
        let restore_err = expect_error(restore(&store, "alpha", 1, &target));
        assert!(
            matches!(restore_err, Error::Corrupt(_)),
            "{bad}: {restore_err:?}"
        );
        assert!(!target.exists());
    }

    // Restore valid files[0] and prove manifest.directories also refuses WAYSIDE.ENV and Wayside.Memory/sub.
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["files"][0]["path"] = serde_json::json!("nested/WAYSIDE.ENV");
    });
    assert_eq!(show(&store, "alpha", 1).unwrap().sequence, 1);
    for bad_dir in ["WAYSIDE.ENV", "Wayside.Memory", "Wayside.Memory/sub"] {
        damage_manifest_json(&store, "alpha", 1, &|value| {
            value["directories"][0] = serde_json::json!(bad_dir);
        });
        let err = expect_error(show(&store, "alpha", 1));
        assert!(matches!(err, Error::Corrupt(_)), "{bad_dir}: {err:?}");
        let target = base.join("target-reserved-dirs");
        let restore_err = expect_error(restore(&store, "alpha", 1, &target));
        assert!(
            matches!(restore_err, Error::Corrupt(_)),
            "{bad_dir}: {restore_err:?}"
        );
        assert!(!target.exists());
    }
}

#[test]
fn restore_and_rewind_refuse_case_colliding_paths_and_parent_segments_on_case_insensitive_target() {
    let base = temp_dir("ws25-case-collide");
    let store = base.join("store");
    let payload = b"shared bytes";
    let digest = sha256_hex(payload);
    let state = make_state(&base.join("state"), &[("Readme.md", payload)]);
    checkpoint(&store, "alpha", &state, None, b"mem").unwrap();
    checkpoint(&store, "alpha", &state, None, b"mem").unwrap();

    // Case 1: top-level leaf collision ("Readme.md" vs "readme.md").
    let ck1_files = checkpoint_dir(&store, "alpha", 1).join("files");
    std::fs::write(ck1_files.join("readme.md"), payload).unwrap();
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["files"] = serde_json::json!([
            {
                "path": "Readme.md",
                "sha256": digest,
                "size": payload.len()
            },
            {
                "path": "readme.md",
                "sha256": digest,
                "size": payload.len()
            }
        ]);
    });

    // Case 2: nested parent-directory case collision ("Sub/a.txt" vs "sub/b.txt").
    let state_nested = make_state(&base.join("state-nested"), &[("Sub/a.txt", payload)]);
    checkpoint(&store, "beta", &state_nested, None, b"mem").unwrap();
    let beta_files = checkpoint_dir(&store, "beta", 1).join("files");
    std::fs::create_dir_all(beta_files.join("sub")).unwrap();
    std::fs::write(beta_files.join("sub").join("b.txt"), payload).unwrap();
    damage_manifest_json(&store, "beta", 1, &|value| {
        value["files"] = serde_json::json!([
            {
                "path": "Sub/a.txt",
                "sha256": digest,
                "size": payload.len()
            },
            {
                "path": "sub/b.txt",
                "sha256": digest,
                "size": payload.len()
            }
        ]);
    });

    let probe_lower = base.join("fs-probe-lower");
    let probe_upper = base.join("FS-PROBE-LOWER");
    std::fs::write(&probe_lower, b"1").unwrap();
    let fs_is_case_insensitive = probe_upper.exists();
    std::fs::remove_file(&probe_lower).unwrap();

    let target = base.join("restored");
    let nested_target = base.join("restored-nested");
    if fs_is_case_insensitive {
        let err = expect_error(restore(&store, "alpha", 1, &target));
        assert!(matches!(err, Error::Target(_)), "{err:?}");
        assert!(
            err.message().contains("case insensitive filesystem"),
            "{}",
            err.message()
        );
        assert!(!target.exists(), "target must stay absent after refusal");

        let rewind_target = base.join("rewound");
        let rewind_err = expect_error(rewind(&store, "alpha", 1, &rewind_target));
        assert!(matches!(rewind_err, Error::Target(_)), "{rewind_err:?}");
        assert!(!rewind_target.exists());

        let nested_err = expect_error(restore(&store, "beta", 1, &nested_target));
        assert!(matches!(nested_err, Error::Target(_)), "{nested_err:?}");
        assert!(
            nested_err.message().contains("'Sub/a.txt'")
                && nested_err.message().contains("'sub/b.txt'"),
            "{}",
            nested_err.message()
        );
        assert!(!nested_target.exists());

        // An existing empty target is checked directly, stays empty, and leaves zero probe residue.
        let empty_target = base.join("empty-target");
        std::fs::create_dir_all(&empty_target).unwrap();
        let empty_err = expect_error(restore(&store, "alpha", 1, &empty_target));
        assert!(matches!(empty_err, Error::Target(_)), "{empty_err:?}");
        assert_eq!(std::fs::read_dir(&empty_target).unwrap().count(), 0);
        for entry in std::fs::read_dir(&base).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            assert!(
                !name.starts_with(".wayside-case-"),
                "probe residue left behind: {name}"
            );
        }
    } else {
        restore(&store, "alpha", 1, &target).unwrap();
        assert_eq!(std::fs::read(target.join("Readme.md")).unwrap(), payload);
        assert_eq!(std::fs::read(target.join("readme.md")).unwrap(), payload);
        restore(&store, "beta", 1, &nested_target).unwrap();
        assert_eq!(
            std::fs::read(nested_target.join("Sub/a.txt")).unwrap(),
            payload
        );
        assert_eq!(
            std::fs::read(nested_target.join("sub/b.txt")).unwrap(),
            payload
        );
    }
}

#[cfg(windows)]
#[test]
fn restore_and_verify_and_fork_refuse_windows_reserved_device_stems() {
    let base = temp_dir("ws25-win32-device");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("plain.txt", b"plain")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    // Stage CON.txt in files: restore must fail with Error::Target before read_verified opens CON.txt,
    // and verify/fork must fail with Error::Corrupt before opening CON.txt.
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["files"][0]["path"] = serde_json::json!("CON.txt");
    });
    let target = base.join("target");
    let err = expect_error(restore(&store, "alpha", 1, &target));
    assert!(matches!(err, Error::Target(_)), "{err:?}");
    assert!(!target.exists());
    assert!(matches!(
        expect_error(wayside::verify_checkpoint(&store, "alpha", 1)),
        Error::Corrupt(_)
    ));
    assert!(matches!(
        expect_error(wayside::verify_checkpoint_strict(&store, "alpha", 1)),
        Error::Corrupt(_)
    ));
    assert!(matches!(
        expect_error(fork(&store, "alpha", 1, "beta")),
        Error::Corrupt(_)
    ));

    // Also test directories carrying aux.txt.
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["files"][0]["path"] = serde_json::json!("plain.txt");
        value["format"] = serde_json::json!("wayside-checkpoint/2");
        value["directories"] = serde_json::json!(["aux.txt"]);
    });
    let dir_err = expect_error(restore(&store, "alpha", 1, &target));
    assert!(matches!(dir_err, Error::Target(_)), "{dir_err:?}");
    assert!(!target.exists());
    assert!(matches!(
        expect_error(wayside::verify_checkpoint(&store, "alpha", 1)),
        Error::Corrupt(_)
    ));
}

#[cfg(unix)]
#[test]
fn broken_symlink_at_sequence_slot_is_refused_as_corrupt_across_all_operations() {
    let base = temp_dir("ws25-broken-seq-link");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let ck_dir = store.join("sessions").join("alpha").join("checkpoints");
    std::fs::create_dir_all(&ck_dir).unwrap();
    std::os::unix::fs::symlink(base.join("nowhere"), ck_dir.join("000001")).unwrap();

    // Next checkpoint advances past damaged slot 1 to sequence 2, allowing rewind to target slot 1 too.
    let manifest = checkpoint(&store, "alpha", &state, None, b"").unwrap();
    assert_eq!(manifest.sequence, 2);

    assert!(matches!(
        expect_error(list_checkpoints(&store, "alpha")),
        Error::Corrupt(_)
    ));
    assert!(matches!(
        expect_error(show(&store, "alpha", 1)),
        Error::Corrupt(_)
    ));
    assert!(matches!(
        expect_error(wayside::verify_checkpoint(&store, "alpha", 1)),
        Error::Corrupt(_)
    ));
    assert!(matches!(
        expect_error(restore(&store, "alpha", 1, &base.join("restore-target"))),
        Error::Corrupt(_)
    ));
    assert!(matches!(
        expect_error(rewind(&store, "alpha", 1, &base.join("rewind-target"))),
        Error::Corrupt(_)
    ));
    assert!(matches!(
        expect_error(fork(&store, "alpha", 1, "beta")),
        Error::Corrupt(_)
    ));
    assert!(!base.join("restore-target").exists());
    assert!(!base.join("rewind-target").exists());
}

#[test]
fn regular_file_at_sequence_slot_is_refused_as_corrupt_across_all_operations() {
    let base = temp_dir("ws25-file-seq-slot");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let ck_dir = store.join("sessions").join("alpha").join("checkpoints");
    std::fs::create_dir_all(&ck_dir).unwrap();
    std::fs::write(ck_dir.join("000001"), b"not a directory").unwrap();

    let manifest = checkpoint(&store, "alpha", &state, None, b"").unwrap();
    assert_eq!(manifest.sequence, 2);

    assert!(matches!(
        expect_error(list_checkpoints(&store, "alpha")),
        Error::Corrupt(_)
    ));
    assert!(matches!(
        expect_error(show(&store, "alpha", 1)),
        Error::Corrupt(_)
    ));
    assert!(matches!(
        expect_error(wayside::verify_checkpoint(&store, "alpha", 1)),
        Error::Corrupt(_)
    ));
    assert!(matches!(
        expect_error(restore(&store, "alpha", 1, &base.join("restore-target"))),
        Error::Corrupt(_)
    ));
    assert!(matches!(
        expect_error(rewind(&store, "alpha", 1, &base.join("rewind-target"))),
        Error::Corrupt(_)
    ));
    assert!(matches!(
        expect_error(fork(&store, "alpha", 1, "beta")),
        Error::Corrupt(_)
    ));
    assert!(!base.join("restore-target").exists());
    assert!(!base.join("rewind-target").exists());
}

#[cfg(unix)]
#[test]
fn symlink_at_wayside_lock_is_refused_as_corrupt_by_checkpoint_and_fork() {
    let base = temp_dir("ws25-lock-symlink");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();

    let lock_path = store.join("wayside.lock");
    let outside = base.join("outside.lock");
    std::fs::write(&outside, b"outside").unwrap();
    std::fs::remove_file(&lock_path).unwrap();
    std::os::unix::fs::symlink(&outside, &lock_path).unwrap();

    let ck_err = expect_error(checkpoint(&store, "alpha", &state, None, b""));
    assert!(matches!(ck_err, Error::Corrupt(_)), "{ck_err:?}");
    assert!(
        ck_err.message().contains("the lock file"),
        "{}",
        ck_err.message()
    );
    let fork_err = expect_error(fork(&store, "alpha", 1, "beta"));
    assert!(matches!(fork_err, Error::Corrupt(_)), "{fork_err:?}");

    // Dangling symlink at wayside.lock is also refused as Corrupt without creating the target.
    std::fs::remove_file(&lock_path).unwrap();
    let dangling_target = base.join("never-created.lock");
    std::os::unix::fs::symlink(&dangling_target, &lock_path).unwrap();
    let dangling_err = expect_error(checkpoint(&store, "alpha", &state, None, b""));
    assert!(
        matches!(dangling_err, Error::Corrupt(_)),
        "{dangling_err:?}"
    );
    assert!(!dangling_target.exists());
}

#[cfg(unix)]
#[test]
fn store_lock_detects_mid_flight_unlink_and_waits_on_replacement_inode() {
    use std::os::unix::fs::MetadataExt;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Barrier};

    let base = temp_dir("ws25-lock-unlink");
    let store = base.join("store");
    std::fs::create_dir_all(&store).unwrap();
    let lock_path = store.join("wayside.lock");

    // Open and lock initial wayside.lock inode I_1.
    let first_lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .unwrap();
    first_lock.lock().unwrap();
    let first_ino = first_lock.metadata().unwrap().ino();

    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let start_barrier = Arc::new(Barrier::new(2));
    let start_bg = Arc::clone(&start_barrier);
    let finished = Arc::new(AtomicBool::new(false));
    let finished_bg = Arc::clone(&finished);
    let store_bg = store.clone();
    let state_bg = state.clone();

    let waiter = std::thread::spawn(move || {
        start_bg.wait();
        let manifest = checkpoint(&store_bg, "alpha", &state_bg, None, b"").unwrap();
        finished_bg.store(true, Ordering::SeqCst);
        manifest
    });

    // Barrier guarantees the waiter thread is live and entering checkpoint immediately.
    start_barrier.wait();
    std::thread::sleep(Duration::from_millis(60));
    assert!(!finished.load(Ordering::SeqCst));

    // Unlink I_1 while waiter is blocked on it, then create and lock replacement I_2.
    std::fs::remove_file(&lock_path).unwrap();
    let second_lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .unwrap();
    second_lock.lock().unwrap();
    let second_ino = second_lock.metadata().unwrap().ino();
    assert_ne!(first_ino, second_ino);

    // Release I_1: waiter wakes, sees I_1 != I_2 via (dev, ino), and must now block on I_2.
    first_lock.unlock().unwrap();
    drop(first_lock);
    std::thread::sleep(Duration::from_millis(80));
    assert!(
        !finished.load(Ordering::SeqCst),
        "waiter entered critical section on unlinked inode while replacement lock stood held"
    );

    // Release I_2: waiter now acquires I_2 and publishes sequence 1.
    second_lock.unlock().unwrap();
    let manifest = waiter.join().unwrap();
    assert_eq!(manifest.sequence, 1);
    assert_eq!(
        std::fs::symlink_metadata(&lock_path).unwrap().ino(),
        second_ino
    );
}

// WS-S2, WS-26: env file ingestion. The parser's grammar is
// pinned rule by rule at the library seat, and the file
// refusal shapes stand beside the grammar pins.

fn ingest(
    store: &Path,
    session: &str,
    state: &Path,
    env: Option<&BTreeMap<String, String>>,
    memory: Option<&[u8]>,
    sources: IngestSources<'_>,
) -> wayside::Result<wayside::Manifest> {
    checkpoint_with_ingestion(store, session, state, env, memory, &[], sources)
}

#[test]
fn env_file_pairs_are_recorded_by_checkpoint() {
    let base = temp_dir("env-file-records");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let file = base.join("pairs.env");
    std::fs::write(
        &file,
        b"# Written by wayside. Env recorded by the checkpoint, restored as a file.\n\
          # a comment\n\n   \nMODE=from file\nLEVEL=3\n",
    )
    .unwrap();
    let manifest = ingest(
        &store,
        "alpha",
        &state,
        None,
        Some(b""),
        IngestSources {
            env_file: Some(&file),
            resume: false,
        },
    )
    .unwrap();
    assert_eq!(
        manifest.env,
        env_of(&[("LEVEL", "3"), ("MODE", "from file")])
    );
}

#[test]
fn env_file_grammar_takes_the_last_duplicate_and_the_whole_value() {
    let base = temp_dir("env-file-grammar");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let file = base.join("pairs.env");
    let bytes = b"\xef\xbb\xbfFIRST=one\r\nSECOND=two=2\nFIRST=last\nTHIRD=trailing space \nFOURTH=plain\nFIFTH=value\r";
    std::fs::write(&file, bytes).unwrap();
    let manifest = ingest(
        &store,
        "alpha",
        &state,
        None,
        Some(b""),
        IngestSources {
            env_file: Some(&file),
            resume: false,
        },
    )
    .unwrap();
    assert_eq!(
        manifest.env,
        env_of(&[
            ("FIFTH", "value"),
            ("FIRST", "last"),
            ("FOURTH", "plain"),
            ("SECOND", "two=2"),
            ("THIRD", "trailing space "),
        ])
    );
}

#[test]
fn env_file_line_without_an_equals_sign_refuses_naming_file_and_line() {
    let base = temp_dir("env-file-no-equals");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let file = base.join("pairs.env");
    std::fs::write(&file, b"GOOD=1\n# a comment\nNOEQUALS\n").unwrap();
    let error = expect_error(ingest(
        &store,
        "alpha",
        &state,
        None,
        Some(b""),
        IngestSources {
            env_file: Some(&file),
            resume: false,
        },
    ));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error.message().contains(&format!(
            "the env file at {} carries no equals sign",
            file.display()
        )),
        "{}",
        error.message()
    );
    assert!(error.message().contains("on line 3"), "{}", error.message());
}

#[test]
fn env_file_refuses_a_missing_file_and_a_directory() {
    let base = temp_dir("env-file-shapes");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let missing = base.join("missing.env");
    let error = expect_error(ingest(
        &store,
        "alpha",
        &state,
        None,
        Some(b""),
        IngestSources {
            env_file: Some(&missing),
            resume: false,
        },
    ));
    assert!(
        error.message().contains("is not a regular file"),
        "{}",
        error.message()
    );
    let error = expect_error(ingest(
        &store,
        "alpha",
        &state,
        None,
        Some(b""),
        IngestSources {
            env_file: Some(&state),
            resume: false,
        },
    ));
    assert!(
        error.message().contains("is not a regular file"),
        "{}",
        error.message()
    );
}

#[cfg(unix)]
#[test]
fn env_file_refuses_a_symbolic_link() {
    let base = temp_dir("env-file-link");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let real = base.join("real.env");
    std::fs::write(&real, b"A=1\n").unwrap();
    let link = base.join("link.env");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let error = expect_error(ingest(
        &store,
        "alpha",
        &state,
        None,
        Some(b""),
        IngestSources {
            env_file: Some(&link),
            resume: false,
        },
    ));
    assert!(
        error.message().contains("is a symbolic link"),
        "{}",
        error.message()
    );
}

#[test]
fn env_file_pairs_pass_the_standing_validation() {
    let base = temp_dir("env-file-validation");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let file = base.join("pairs.env");
    std::fs::write(&file, b"export KEY=value\n").unwrap();
    let error = expect_error(ingest(
        &store,
        "alpha",
        &state,
        None,
        Some(b""),
        IngestSources {
            env_file: Some(&file),
            resume: false,
        },
    ));
    assert!(
        error.message().contains("invalid env, the env key"),
        "{}",
        error.message()
    );
    assert!(
        error.message().contains("is not a sound env name"),
        "{}",
        error.message()
    );
}

#[test]
fn env_file_refuses_non_utf8_content() {
    let base = temp_dir("env-file-nonutf8");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let file = base.join("pairs.env");
    std::fs::write(&file, b"A=\xff\n").unwrap();
    let error = expect_error(ingest(
        &store,
        "alpha",
        &state,
        None,
        Some(b""),
        IngestSources {
            env_file: Some(&file),
            resume: false,
        },
    ));
    assert!(
        error.message().contains("is not valid UTF-8 text"),
        "{}",
        error.message()
    );
}

#[test]
fn env_file_inside_the_state_directory_is_ingested_and_recorded() {
    let base = temp_dir("env-file-inside");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("a.txt", b"a"), ("pairs.env", b"MODE=inside\n")],
    );
    let inside = state.join("pairs.env");
    let manifest = ingest(
        &store,
        "alpha",
        &state,
        None,
        Some(b""),
        IngestSources {
            env_file: Some(&inside),
            resume: false,
        },
    )
    .unwrap();
    assert_eq!(manifest.env, env_of(&[("MODE", "inside")]));
    let paths: Vec<&str> = manifest
        .files
        .iter()
        .map(|entry| entry.path.as_str())
        .collect();
    assert_eq!(paths, ["a.txt", "pairs.env"]);
}

// WS-S2, WS-26: resume. The round trip is the slice's reason
// to stand: a restored tree checkpoints again with no hand
// deletion, and the second manifest reproduces the first at
// the env and memory seats exactly.

#[test]
fn resume_round_trip_reproduces_env_and_memory() {
    let base = temp_dir("resume-round-trip");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("a.txt", b"alpha"), ("sub/b.txt", b"nested")],
    );
    let env = env_of(&[("KEEP", "first"), ("MODE", "one")]);
    let first = checkpoint(&store, "alpha", &state, Some(&env), b"memory one").unwrap();
    let restored = base.join("restored");
    restore(&store, "alpha", 1, &restored).unwrap();
    let second = ingest(
        &store,
        "beta",
        &restored,
        None,
        None,
        IngestSources {
            env_file: None,
            resume: true,
        },
    )
    .unwrap();
    assert_eq!(second.env, first.env);
    assert_eq!(second.memory, first.memory);
    let first_paths: Vec<&str> = first
        .files
        .iter()
        .map(|entry| entry.path.as_str())
        .collect();
    let second_paths: Vec<&str> = second
        .files
        .iter()
        .map(|entry| entry.path.as_str())
        .collect();
    assert_eq!(second_paths, first_paths);
}

#[test]
fn resume_with_only_a_standing_env_file_reads_that_seat() {
    let base = temp_dir("resume-env-only");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("a.txt", b"a"), ("wayside.env", b"MODE=standing\n")],
    );
    let manifest = ingest(
        &store,
        "alpha",
        &state,
        None,
        None,
        IngestSources {
            env_file: None,
            resume: true,
        },
    )
    .unwrap();
    assert_eq!(manifest.env, env_of(&[("MODE", "standing")]));
    assert_eq!(manifest.memory.sha256, EMPTY_SHA256);
    assert!(manifest.files.iter().all(|entry| entry.path == "a.txt"));
}

#[test]
fn resume_with_only_a_standing_memory_file_reads_that_seat() {
    let base = temp_dir("resume-memory-only");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("a.txt", b"a"), ("wayside.memory", b"standing memory")],
    );
    let manifest = ingest(
        &store,
        "alpha",
        &state,
        None,
        None,
        IngestSources {
            env_file: None,
            resume: true,
        },
    )
    .unwrap();
    assert!(manifest.env.is_empty());
    assert_eq!(manifest.memory.size, 15);
    assert_eq!(manifest.memory.sha256, sha256_hex(b"standing memory"));
    assert!(manifest.files.iter().all(|entry| entry.path == "a.txt"));
}

#[test]
fn resume_refuses_a_case_variant_of_a_reserved_name() {
    let base = temp_dir("resume-case-variant");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("a.txt", b"a"), ("Wayside.env", b"MODE=x\n")],
    );
    let error = expect_error(ingest(
        &store,
        "alpha",
        &state,
        None,
        None,
        IngestSources {
            env_file: None,
            resume: true,
        },
    ));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error
            .message()
            .contains("the state directory holds a top level file named Wayside.env"),
        "{}",
        error.message()
    );
    assert!(
        error.message().contains("which is a name restore writes"),
        "{}",
        error.message()
    );
}

#[test]
fn composition_precedence_holds_at_each_seat() {
    let base = temp_dir("resume-precedence");
    let store = base.join("store");
    // Explicit pairs win over a named env file, key by key.
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let file = base.join("pairs.env");
    std::fs::write(&file, b"A=file\nB=file\n").unwrap();
    let explicit = env_of(&[("B", "explicit")]);
    let manifest = ingest(
        &store,
        "alpha",
        &state,
        Some(&explicit),
        Some(b""),
        IngestSources {
            env_file: Some(&file),
            resume: false,
        },
    )
    .unwrap();
    assert_eq!(manifest.env, env_of(&[("A", "file"), ("B", "explicit")]));
    // A named env file wins over the standing wayside.env,
    // and the standing memory still resumes at its own seat.
    let state2 = make_state(
        &base.join("state2"),
        &[
            ("a.txt", b"a"),
            ("wayside.env", b"A=standing\n"),
            ("wayside.memory", b"standing memory"),
        ],
    );
    let manifest = ingest(
        &store,
        "beta",
        &state2,
        None,
        None,
        IngestSources {
            env_file: Some(&file),
            resume: true,
        },
    )
    .unwrap();
    assert_eq!(manifest.env, env_of(&[("A", "file"), ("B", "file")]));
    assert_eq!(manifest.memory.sha256, sha256_hex(b"standing memory"));
    // A named memory document wins over the standing
    // wayside.memory, and the standing env still resumes.
    let manifest = ingest(
        &store,
        "gamma",
        &state2,
        None,
        Some(b"named memory"),
        IngestSources {
            env_file: None,
            resume: true,
        },
    )
    .unwrap();
    assert_eq!(manifest.env, env_of(&[("A", "standing")]));
    assert_eq!(manifest.memory.sha256, sha256_hex(b"named memory"));
}

#[test]
fn cli_checkpoint_reads_an_env_file_and_resumes_a_restored_tree() {
    let base = temp_dir("cli-ingest");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"a")]);
    let file = base.join("pairs.env");
    std::fs::write(&file, b"MODE=cli\n").unwrap();
    let file_arg = file.display().to_string();
    let state_arg = state.display().to_string();
    let output = run_cli(
        &store,
        &[
            "checkpoint",
            "--state",
            &state_arg,
            "--from-env-file",
            &file_arg,
            "alpha",
        ],
    );
    assert_eq!(output.status, 0, "{}", output.stderr);
    let shown = run_cli(&store, &["show", "alpha", "1"]);
    assert_eq!(shown.status, 0, "{}", shown.stderr);
    assert!(
        shown.stdout.contains("\"MODE\": \"cli\""),
        "{}",
        shown.stdout
    );
    let target = base.join("restored");
    let target_arg = target.display().to_string();
    let output = run_cli(&store, &["restore", "--target", &target_arg, "alpha", "1"]);
    assert_eq!(output.status, 0, "{}", output.stderr);
    let output = run_cli(
        &store,
        &["checkpoint", "--state", &target_arg, "--resume", "beta"],
    );
    assert_eq!(output.status, 0, "{}", output.stderr);
    let shown = run_cli(&store, &["show", "beta", "1"]);
    assert!(
        shown.stdout.contains("\"MODE\": \"cli\""),
        "{}",
        shown.stdout
    );
}

// WS-S2, WS-26: the out options, pinned at the command line
// seat where the arguments live.

#[test]
fn cli_out_options_write_the_generated_files_outside_the_tree() {
    let base = temp_dir("cli-outs");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"alpha")]);
    let env = env_of(&[("MODE", "one")]);
    checkpoint(&store, "alpha", &state, Some(&env), b"memory one").unwrap();
    let control = base.join("control");
    restore(&store, "alpha", 1, &control).unwrap();
    let target = base.join("target");
    let target_arg = target.display().to_string();
    let env_out = base.join("env.out");
    let env_out_arg = env_out.display().to_string();
    let memory_out = base.join("memory.out");
    let memory_out_arg = memory_out.display().to_string();
    let output = run_cli(
        &store,
        &[
            "restore",
            "--target",
            &target_arg,
            "--env-out",
            &env_out_arg,
            "--memory-out",
            &memory_out_arg,
            "alpha",
            "1",
        ],
    );
    assert_eq!(output.status, 0, "{}", output.stderr);
    assert!(!target.join("wayside.env").exists());
    assert!(!target.join("wayside.memory").exists());
    assert_eq!(std::fs::read(target.join("a.txt")).unwrap(), b"alpha");
    assert_eq!(
        std::fs::read(&env_out).unwrap(),
        std::fs::read(control.join("wayside.env")).unwrap()
    );
    assert_eq!(std::fs::read(&memory_out).unwrap(), b"memory one");
}

#[test]
fn cli_out_options_refuse_the_named_shapes() {
    let base = temp_dir("cli-outs-refused");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"alpha")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let store_arg = store.display().to_string();
    // An out path that is a directory.
    let target = base.join("t-dir");
    let target_arg = target.display().to_string();
    let output = run_cli(
        &store,
        &[
            "restore",
            "--target",
            &target_arg,
            "--env-out",
            &store_arg,
            "alpha",
            "1",
        ],
    );
    assert_eq!(output.status, 2, "{}", output.stderr);
    assert!(
        output.stderr.contains("is a directory"),
        "{}",
        output.stderr
    );
    // The two out paths naming one file.
    let one = base.join("one.out");
    let one_arg = one.display().to_string();
    let output = run_cli(
        &store,
        &[
            "restore",
            "--target",
            &target_arg,
            "--env-out",
            &one_arg,
            "--memory-out",
            &one_arg,
            "alpha",
            "1",
        ],
    );
    assert_eq!(output.status, 2, "{}", output.stderr);
    assert!(
        output.stderr.contains("name one file for both"),
        "{}",
        output.stderr
    );
    // An out path whose parent does not stand.
    let orphan = base.join("no-parent").join("env.out");
    let orphan_arg = orphan.display().to_string();
    let output = run_cli(
        &store,
        &[
            "restore",
            "--target",
            &target_arg,
            "--env-out",
            &orphan_arg,
            "alpha",
            "1",
        ],
    );
    assert_eq!(output.status, 2, "{}", output.stderr);
    assert!(
        output.stderr.contains("has no standing parent directory"),
        "{}",
        output.stderr
    );
    // An out path inside the target, with the target standing.
    std::fs::create_dir_all(&target).unwrap();
    let inside = target.join("env.out");
    let inside_arg = inside.display().to_string();
    let output = run_cli(
        &store,
        &[
            "restore",
            "--target",
            &target_arg,
            "--env-out",
            &inside_arg,
            "alpha",
            "1",
        ],
    );
    assert_eq!(output.status, 2, "{}", output.stderr);
    assert!(
        output.stderr.contains("stands inside the restore target"),
        "{}",
        output.stderr
    );
    assert!(std::fs::read_dir(&target).unwrap().next().is_none());
    // An out path inside the store.
    let in_store = store.join("env.out");
    let in_store_arg = in_store.display().to_string();
    let target2 = base.join("t-store");
    let target2_arg = target2.display().to_string();
    let output = run_cli(
        &store,
        &[
            "restore",
            "--target",
            &target2_arg,
            "--env-out",
            &in_store_arg,
            "alpha",
            "1",
        ],
    );
    assert_eq!(output.status, 2, "{}", output.stderr);
    assert!(
        output.stderr.contains("stands inside the store"),
        "{}",
        output.stderr
    );
    assert!(!target2.exists());
}

#[cfg(unix)]
#[test]
fn cli_out_option_refuses_a_symbolic_link() {
    let base = temp_dir("cli-out-link");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"alpha")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let real = base.join("real.out");
    std::fs::write(&real, b"standing").unwrap();
    let link = base.join("link.out");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let target = base.join("target");
    let target_arg = target.display().to_string();
    let link_arg = link.display().to_string();
    let output = run_cli(
        &store,
        &[
            "restore",
            "--target",
            &target_arg,
            "--env-out",
            &link_arg,
            "alpha",
            "1",
        ],
    );
    assert_eq!(output.status, 2, "{}", output.stderr);
    assert!(
        output.stderr.contains("is a symbolic link"),
        "{}",
        output.stderr
    );
    assert_eq!(std::fs::read(&real).unwrap(), b"standing");
}

#[test]
fn out_files_do_not_stand_after_a_failed_restore() {
    let base = temp_dir("outs-failed-restore");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"original bytes")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let payload = checkpoint_dir(&store, "alpha", 1)
        .join("files")
        .join("a.txt");
    let mut damaged = std::fs::read(&payload).unwrap();
    damaged[0] ^= 0xff;
    std::fs::write(&payload, &damaged).unwrap();
    let target = base.join("target");
    let target_arg = target.display().to_string();
    let env_out = base.join("env.out");
    let env_out_arg = env_out.display().to_string();
    let memory_out = base.join("memory.out");
    let memory_out_arg = memory_out.display().to_string();
    let output = run_cli(
        &store,
        &[
            "restore",
            "--target",
            &target_arg,
            "--env-out",
            &env_out_arg,
            "--memory-out",
            &memory_out_arg,
            "alpha",
            "1",
        ],
    );
    assert_eq!(output.status, 2, "{}", output.stderr);
    assert!(!env_out.exists());
    assert!(!memory_out.exists());
    assert!(!target.exists());
}

// WS-S2, WS-27: the overwrite protocol. The whole tree is
// compared byte for byte through tree_bytes, and the residue
// discipline is read off the target's parent directory.

fn overwrite() -> RestoreOptions {
    RestoreOptions {
        overwrite: true,
        ..RestoreOptions::default()
    }
}

fn staging_siblings(parent: &Path) -> Vec<String> {
    std::fs::read_dir(parent)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".wayside-stage-") || name.starts_with(".wayside-backup-"))
        .collect()
}

#[test]
fn overwrite_replaces_a_populated_target_wholly() {
    let base = temp_dir("overwrite-wholly");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("a.txt", b"alpha"), ("sub/b.txt", b"nested")],
    );
    let env = env_of(&[("MODE", "one")]);
    checkpoint(&store, "alpha", &state, Some(&env), b"memory one").unwrap();
    let control = base.join("control");
    restore(&store, "alpha", 1, &control).unwrap();
    let target = make_state(
        &base.join("target"),
        &[
            ("a.txt", b"STALE"),
            ("extra.txt", b"extra"),
            ("junk/deep.txt", b"junk"),
            ("sub/b.txt", b"old nested"),
        ],
    );
    restore_with_options(&store, "alpha", 1, &target, &overwrite()).unwrap();
    assert_eq!(tree_bytes(&target), tree_bytes(&control));
    assert!(staging_siblings(&base).is_empty());
}

#[test]
fn overwrite_preserves_a_file_and_a_subtree_byte_for_byte() {
    let base = temp_dir("overwrite-preserve");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[
            ("a.txt", b"alpha"),
            ("keep.txt", b"checkpoint keep"),
            ("sub/other.txt", b"other"),
            ("vendor/lib.bin", b"checkpoint lib"),
        ],
    );
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let target = make_state(
        &base.join("target"),
        &[
            ("a.txt", b"STALE"),
            ("keep.txt", b"target keep"),
            ("sub/keep.txt", b"target nested keep"),
            ("sub/other.txt", b"old other"),
            ("vendor/lib.bin", b"target lib"),
            ("vendor/extra.bin", b"target extra"),
        ],
    );
    let options = RestoreOptions {
        overwrite: true,
        preserve: vec![
            "keep.txt".to_string(),
            "sub/keep.txt".to_string(),
            "vendor".to_string(),
        ],
        ..RestoreOptions::default()
    };
    restore_with_options(&store, "alpha", 1, &target, &options).unwrap();
    assert_eq!(std::fs::read(target.join("a.txt")).unwrap(), b"alpha");
    assert_eq!(
        std::fs::read(target.join("keep.txt")).unwrap(),
        b"target keep"
    );
    assert_eq!(
        std::fs::read(target.join("sub/keep.txt")).unwrap(),
        b"target nested keep"
    );
    assert_eq!(
        std::fs::read(target.join("sub/other.txt")).unwrap(),
        b"other"
    );
    assert_eq!(
        std::fs::read(target.join("vendor/lib.bin")).unwrap(),
        b"target lib"
    );
    assert_eq!(
        std::fs::read(target.join("vendor/extra.bin")).unwrap(),
        b"target extra"
    );
    assert!(staging_siblings(&base).is_empty());
}

#[test]
fn overwrite_with_a_preserved_path_standing_in_neither_tree_is_a_no_op() {
    let base = temp_dir("overwrite-preserve-ghost");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"alpha")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let control = base.join("control");
    restore(&store, "alpha", 1, &control).unwrap();
    let target = make_state(&base.join("target"), &[("stale.txt", b"stale")]);
    let options = RestoreOptions {
        overwrite: true,
        preserve: vec!["ghost.txt".to_string()],
        ..RestoreOptions::default()
    };
    restore_with_options(&store, "alpha", 1, &target, &options).unwrap();
    assert_eq!(tree_bytes(&target), tree_bytes(&control));
}

#[test]
fn overwrite_refuses_an_unsafe_preserved_path() {
    let base = temp_dir("overwrite-preserve-unsafe");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"alpha")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let target = make_state(&base.join("target"), &[("mine.txt", b"mine")]);
    let before = tree_bytes(&target);
    for bad in ["../escape", "/absolute", "a:b"] {
        let options = RestoreOptions {
            overwrite: true,
            preserve: vec![bad.to_string()],
            ..RestoreOptions::default()
        };
        let error = expect_error(restore_with_options(&store, "alpha", 1, &target, &options));
        assert!(matches!(error, Error::Wayside(_)), "{error:?}");
        assert!(
            error.message().contains("is not a safe relative path"),
            "{}",
            error.message()
        );
    }
    assert_eq!(tree_bytes(&target), before);
}

#[test]
fn overwrite_leaves_a_populated_target_untouched_by_a_damaged_payload() {
    let base = temp_dir("overwrite-damaged");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"original bytes")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let payload = checkpoint_dir(&store, "alpha", 1)
        .join("files")
        .join("a.txt");
    let mut damaged = std::fs::read(&payload).unwrap();
    damaged[0] ^= 0xff;
    std::fs::write(&payload, &damaged).unwrap();
    let target = make_state(
        &base.join("target"),
        &[("mine.txt", b"mine"), ("deep/keep.txt", b"keep")],
    );
    let before = tree_bytes(&target);
    let error = expect_error(restore_with_options(
        &store,
        "alpha",
        1,
        &target,
        &overwrite(),
    ));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert_eq!(tree_bytes(&target), before);
    assert!(staging_siblings(&base).is_empty());
}

#[test]
fn overwrite_refuses_a_file_at_the_target_path() {
    let base = temp_dir("overwrite-file-target");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"alpha")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let target = base.join("target");
    std::fs::write(&target, b"a file, not a directory").unwrap();
    let error = expect_error(restore_with_options(
        &store,
        "alpha",
        1,
        &target,
        &overwrite(),
    ));
    assert!(matches!(error, Error::Target(_)), "{error:?}");
    assert!(
        error.message().contains("exists and is not a directory"),
        "{}",
        error.message()
    );
    assert_eq!(std::fs::read(&target).unwrap(), b"a file, not a directory");
}

#[test]
fn overwrite_exchanges_entries_whose_type_changes() {
    let base = temp_dir("overwrite-type-change");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("thing", b"now a file"), ("dir/sub.txt", b"nested")],
    );
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let target = base.join("target");
    std::fs::create_dir_all(target.join("thing")).unwrap();
    std::fs::write(target.join("thing/inner.txt"), b"was a directory").unwrap();
    std::fs::write(target.join("dir"), b"was a file").unwrap();
    restore_with_options(&store, "alpha", 1, &target, &overwrite()).unwrap();
    assert!(target.join("thing").is_file());
    assert_eq!(std::fs::read(target.join("thing")).unwrap(), b"now a file");
    assert!(target.join("dir").is_dir());
    assert_eq!(
        std::fs::read(target.join("dir/sub.txt")).unwrap(),
        b"nested"
    );
    assert!(staging_siblings(&base).is_empty());
}

#[test]
fn overwrite_ignores_a_foreign_staging_sibling() {
    let base = temp_dir("overwrite-foreign-stage");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"alpha")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let foreign = base.join(".wayside-stage-foreign");
    std::fs::create_dir_all(&foreign).unwrap();
    std::fs::write(foreign.join("marker.txt"), b"not ours").unwrap();
    let target = make_state(&base.join("target"), &[("stale.txt", b"stale")]);
    restore_with_options(&store, "alpha", 1, &target, &overwrite()).unwrap();
    assert_eq!(
        std::fs::read(foreign.join("marker.txt")).unwrap(),
        b"not ours"
    );
    assert_eq!(staging_siblings(&base), [".wayside-stage-foreign"]);
}

#[test]
fn rewind_with_options_overwrites_to_an_earlier_checkpoint() {
    let base = temp_dir("rewind-overwrite");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"first")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    std::fs::write(state.join("a.txt"), b"second").unwrap();
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let target = make_state(
        &base.join("target"),
        &[("a.txt", b"second"), ("extra.txt", b"extra")],
    );
    rewind_with_options(&store, "alpha", 1, &target, &overwrite()).unwrap();
    assert_eq!(std::fs::read(target.join("a.txt")).unwrap(), b"first");
    assert!(!target.join("extra.txt").exists());
}

#[cfg(unix)]
#[test]
fn a_symlinked_target_root_refuses_on_both_paths() {
    let base = temp_dir("link-root");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"alpha")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let real = base.join("real");
    std::fs::create_dir_all(&real).unwrap();
    let link = base.join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    for options in [RestoreOptions::default(), overwrite()] {
        let error = expect_error(restore_with_options(&store, "alpha", 1, &link, &options));
        assert!(matches!(error, Error::Target(_)), "{error:?}");
        assert!(
            error.message().contains("is a symbolic link"),
            "{}",
            error.message()
        );
        assert!(
            error
                .message()
                .contains("restore never writes through a link at the target root"),
            "{}",
            error.message()
        );
    }
    assert!(std::fs::read_dir(&real).unwrap().next().is_none());
}
