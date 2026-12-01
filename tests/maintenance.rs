//! The maintenance pins of WS-S4: the dual lock (WS-37),
//! garbage collection (WS-38), pruning and the next_sequence
//! high-water mark (WS-39), and the sessions listing (WS-40).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use wayside::{
    checkpoint, checkpoint_with_options, gc, list_checkpoints, verify_checkpoint,
    CheckpointOptions, Error, IngestSources,
};
mod common;

use common::{damage_manifest_text, expect_error, make_state, run_cli, sha256_hex};

fn temp_dir(tag: &str) -> PathBuf {
    common::temp_dir("wayside-maintenance", tag)
}

fn env_of(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

fn checkpoint_v3(store: &Path, session: &str, state: &Path, memory: &[u8]) -> wayside::Manifest {
    checkpoint_with_options(
        store,
        session,
        state,
        None,
        Some(memory),
        &[],
        IngestSources::default(),
        CheckpointOptions {
            v3: true,
            ..CheckpointOptions::default()
        },
    )
    .unwrap()
}

/// The lock holder mode of the dual lock pins. Spawned by the
/// pins below as a separate process with the WAYSIDE_LOCKHOLDER_
/// variables set; run by the suite without them it returns at
/// once and asserts nothing. As a holder, it takes the named
/// lock file in the named mode through the std surface, stands
/// a ready file, and holds until the release file stands.
#[test]
fn lock_holder_entry() {
    let Ok(lock_path) = std::env::var("WAYSIDE_LOCKHOLDER_PATH") else {
        return;
    };
    let mode = std::env::var("WAYSIDE_LOCKHOLDER_MODE").unwrap();
    let ready = std::env::var("WAYSIDE_LOCKHOLDER_READY").unwrap();
    let release = std::env::var("WAYSIDE_LOCKHOLDER_RELEASE").unwrap();
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .unwrap();
    if mode == "shared" {
        file.lock_shared().unwrap();
    } else {
        file.lock().unwrap();
    }
    fs::write(&ready, b"held").unwrap();
    let deadline = Instant::now() + Duration::from_secs(120);
    while !Path::new(&release).exists() {
        assert!(
            Instant::now() < deadline,
            "the lock holder was never released"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn spawn_lock_holder(lock_path: &Path, mode: &str, ready: &Path, release: &Path) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .arg("lock_holder_entry")
        .arg("--exact")
        .arg("--nocapture")
        .env("WAYSIDE_LOCKHOLDER_PATH", lock_path)
        .env("WAYSIDE_LOCKHOLDER_MODE", mode)
        .env("WAYSIDE_LOCKHOLDER_READY", ready)
        .env("WAYSIDE_LOCKHOLDER_RELEASE", release)
        .spawn()
        .unwrap()
}

fn wait_until(path: &Path, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !path.exists() {
        assert!(Instant::now() < deadline, "{what} never stood");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn release_and_join(mut holder: Child, release: &Path) {
    fs::write(release, b"go").unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(status) = holder.try_wait().unwrap() {
            assert!(status.success(), "the lock holder failed: {status}");
            return;
        }
        assert!(Instant::now() < deadline, "the lock holder never exited");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn v1_write_creates_no_blobs_lock_and_the_first_v3_write_creates_it() {
    let base = temp_dir("lock-creation");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    let env = env_of(&[("K", "V")]);
    checkpoint(&store, "alpha", &state, Some(&env), b"memory").unwrap();
    assert!(store.join("wayside.lock").is_file());
    assert!(
        !store.join("wayside-blobs.lock").exists(),
        "a /1 write staged no blobs and must create no second lock file"
    );
    checkpoint_v3(&store, "alpha", &state, b"memory");
    assert!(
        store.join("wayside-blobs.lock").is_file(),
        "the first /3 write creates the blobs lock file under the store lock"
    );
}

#[test]
fn v3_checkpoint_waits_while_the_store_lock_is_held() {
    let base = temp_dir("store-lock-wait");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    fs::create_dir_all(&store).unwrap();
    let ready = base.join("ready");
    let release = base.join("release");
    let holder = spawn_lock_holder(
        &store.join("wayside.lock"),
        "exclusive",
        &ready,
        &release,
    );
    wait_until(&ready, "the store lock hold");
    let mut writer = Command::new(env!("CARGO_BIN_EXE_wayside"))
        .arg("--store")
        .arg(&store)
        .arg("checkpoint")
        .arg("alpha")
        .arg("--state")
        .arg(&state)
        .arg("--v3")
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    assert!(
        writer.try_wait().unwrap().is_none(),
        "the /3 checkpoint finished while the store lock was held"
    );
    release_and_join(holder, &release);
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(status) = writer.try_wait().unwrap() {
            assert!(status.success(), "the /3 checkpoint failed: {status}");
            break;
        }
        assert!(Instant::now() < deadline, "the /3 checkpoint never finished");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(list_checkpoints(&store, "alpha").unwrap().len(), 1);
}

#[test]
fn v3_checkpoint_proceeds_under_a_shared_blobs_lock_hold() {
    let base = temp_dir("shared-hold");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    checkpoint_v3(&store, "alpha", &state, b"memory");
    let ready = base.join("ready");
    let release = base.join("release");
    let holder = spawn_lock_holder(
        &store.join("wayside-blobs.lock"),
        "shared",
        &ready,
        &release,
    );
    wait_until(&ready, "the shared blobs lock hold");
    // The writer takes the blobs lock in shared mode too, so
    // the two shared holds compose and the write completes
    // while the hold stands. An exclusive writer acquisition
    // would block here and fail this pin.
    let written = checkpoint_v3(&store, "alpha", &state, b"memory two");
    assert_eq!(written.sequence, 2);
    release_and_join(holder, &release);
}

fn blob_path(store: &Path, sha256: &str) -> PathBuf {
    store.join("blobs").join(&sha256[..2]).join(&sha256[2..])
}

fn plant_blob(store: &Path, bytes: &[u8]) -> String {
    let sha = sha256_hex(bytes);
    let path = blob_path(store, &sha);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, bytes).unwrap();
    sha
}

#[test]
fn gc_on_an_uninitialized_store_is_a_zero_noop() {
    let base = temp_dir("gc-uninitialized");
    let store = base.join("store");
    let report = gc(&store, false).unwrap();
    assert_eq!(report.examined, 0);
    assert_eq!(report.kept, 0);
    assert_eq!(report.removed, 0);
    assert_eq!(report.staging_removed, 0);
    assert_eq!(report.bytes_reclaimed, 0);
    assert!(report.foreign.is_empty());
    assert!(
        store.join("wayside.lock").is_file(),
        "the sweep creates the store root and the store lock as any mutating call does"
    );
    assert!(
        !store.join("blobs").exists(),
        "the sweep must not initialize the store for /3 as a side effect"
    );
    assert!(
        !store.join("wayside-blobs.lock").exists(),
        "the sweep on a store whose blobs do not stand takes no second lock"
    );
}

#[test]
fn gc_with_blobs_removed_by_hand_is_a_zero_noop() {
    let base = temp_dir("gc-blobs-removed");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    checkpoint_v3(&store, "alpha", &state, b"memory");
    fs::remove_dir_all(store.join("blobs")).unwrap();
    let report = gc(&store, false).unwrap();
    assert_eq!(report.examined, 0);
    assert_eq!(report.removed, 0);
    assert_eq!(report.bytes_reclaimed, 0);
    assert!(
        !store.join("blobs").exists(),
        "the sweep does not recreate a blobs directory removed by hand"
    );
}

#[test]
fn gc_sweeps_a_mixed_store_by_the_format_branch() {
    let base = temp_dir("gc-mixed");
    let store = base.join("store");
    let state_v1 = make_state(
        &base.join("state-v1"),
        &[("shared.txt", b"shared"), ("v1.txt", b"only-v1")],
    );
    let env = env_of(&[("K", "V")]);
    checkpoint(&store, "alpha", &state_v1, Some(&env), b"v1 memory").unwrap();
    let state_v3 = make_state(
        &base.join("state-v3"),
        &[("shared.txt", b"shared"), ("v3.txt", b"v3-only")],
    );
    checkpoint_v3(&store, "alpha", &state_v3, b"mem");
    // The /1 manifest records the hash of "only-v1" as a file
    // hash. A census that read /1 hashes as blob addresses
    // would keep the blob planted at that address alive; the
    // format branch of WS-38 must not.
    plant_blob(&store, b"only-v1");
    plant_blob(&store, b"orphan-content");
    let staging = store.join("blobs").join(".tmp-deadbeef");
    fs::write(&staging, b"staging bytes").unwrap();
    // An empty fan-out directory no live blob uses.
    let live_prefixes: Vec<String> = ["shared", "v3-only", "mem", "only-v1", "orphan-content"]
        .iter()
        .map(|bytes| sha256_hex(bytes.as_bytes())[..2].to_string())
        .collect();
    let empty_prefix = ["00", "11", "22", "33", "44", "55"]
        .iter()
        .find(|prefix| !live_prefixes.contains(&prefix.to_string()))
        .unwrap();
    fs::create_dir_all(store.join("blobs").join(empty_prefix)).unwrap();
    // Foreign shapes: a file at the blobs root that is not a
    // staging file, and a badly named file inside a fan-out
    // directory.
    let foreign_root = store.join("blobs").join("notes.txt");
    fs::write(&foreign_root, b"not a blob").unwrap();
    let foreign_prefix = ["ab", "cd", "ef", "12", "34"]
        .iter()
        .find(|prefix| {
            !live_prefixes.contains(&prefix.to_string()) && *prefix != empty_prefix
        })
        .unwrap();
    let foreign_dir = store.join("blobs").join(foreign_prefix);
    fs::create_dir_all(&foreign_dir).unwrap();
    let foreign_inner = foreign_dir.join("not-an-address");
    fs::write(&foreign_inner, b"foreign").unwrap();

    let report = gc(&store, false).unwrap();
    assert_eq!(report.examined, 5, "three live blobs and two orphans");
    assert_eq!(report.kept, 3);
    assert_eq!(report.removed, 2);
    assert_eq!(report.staging_removed, 1);
    assert_eq!(
        report.bytes_reclaimed,
        (b"only-v1".len() + b"orphan-content".len() + b"staging bytes".len()) as u64
    );
    assert_eq!(
        report.foreign,
        vec![
            foreign_inner.display().to_string(),
            foreign_root.display().to_string()
        ]
    );
    assert!(!blob_path(&store, &sha256_hex(b"only-v1")).exists());
    assert!(!blob_path(&store, &sha256_hex(b"orphan-content")).exists());
    assert!(!staging.exists());
    assert!(
        !store.join("blobs").join(empty_prefix).exists(),
        "a fan-out directory that stood empty is removed"
    );
    assert!(foreign_root.is_file(), "foreign shapes stand untouched");
    assert!(foreign_inner.is_file(), "foreign shapes stand untouched");
    assert!(
        foreign_dir.is_dir(),
        "a fan-out directory holding a foreign file stands"
    );
    // The /3 checkpoint still verifies whole after the sweep.
    verify_checkpoint(&store, "alpha", 2).unwrap();
}

#[test]
fn gc_dry_run_reports_the_same_summary_and_deletes_nothing() {
    let base = temp_dir("gc-dry-run");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    checkpoint_v3(&store, "alpha", &state, b"memory");
    plant_blob(&store, b"orphan-content");
    let staging = store.join("blobs").join(".tmp-cafef00d");
    fs::write(&staging, b"12345").unwrap();
    let dry = gc(&store, true).unwrap();
    assert_eq!(dry.removed, 1);
    assert_eq!(dry.staging_removed, 1);
    assert_eq!(
        dry.bytes_reclaimed,
        (b"orphan-content".len() + 5) as u64
    );
    assert!(
        blob_path(&store, &sha256_hex(b"orphan-content")).is_file(),
        "a dry run deletes nothing"
    );
    assert!(staging.is_file(), "a dry run deletes nothing");
    let swept = gc(&store, false).unwrap();
    assert_eq!(swept.examined, dry.examined);
    assert_eq!(swept.kept, dry.kept);
    assert_eq!(swept.removed, dry.removed);
    assert_eq!(swept.staging_removed, dry.staging_removed);
    assert_eq!(swept.bytes_reclaimed, dry.bytes_reclaimed);
    assert!(!blob_path(&store, &sha256_hex(b"orphan-content")).exists());
    assert!(!staging.exists());
}

#[test]
fn gc_refuses_whole_on_a_damaged_manifest() {
    let base = temp_dir("gc-damaged");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    checkpoint_v3(&store, "alpha", &state, b"memory");
    plant_blob(&store, b"orphan-content");
    damage_manifest_text(&store, "alpha", 1, &|text| {
        text[..text.len() / 2].to_string()
    });
    let error = expect_error(gc(&store, false));
    match &error {
        Error::Corrupt(_) => {}
        other => panic!("a damaged manifest must refuse the sweep as Corrupt, got {other:?}"),
    }
    assert!(
        blob_path(&store, &sha256_hex(b"orphan-content")).is_file(),
        "a refused sweep deletes nothing"
    );
}

#[test]
fn gc_waits_for_a_shared_blobs_lock_hold_and_then_sweeps() {
    let base = temp_dir("gc-blobs-wait");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    checkpoint_v3(&store, "alpha", &state, b"memory");
    plant_blob(&store, b"orphan-content");
    let ready = base.join("ready");
    let release = base.join("release");
    let holder = spawn_lock_holder(
        &store.join("wayside-blobs.lock"),
        "shared",
        &ready,
        &release,
    );
    wait_until(&ready, "the shared blobs lock hold");
    let mut sweep = Command::new(env!("CARGO_BIN_EXE_wayside"))
        .arg("--store")
        .arg(&store)
        .arg("gc")
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    assert!(
        sweep.try_wait().unwrap().is_none(),
        "the sweep finished while a writer's shared hold stood"
    );
    release_and_join(holder, &release);
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(status) = sweep.try_wait().unwrap() {
            assert!(status.success(), "the sweep failed: {status}");
            break;
        }
        assert!(Instant::now() < deadline, "the sweep never finished");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        !blob_path(&store, &sha256_hex(b"orphan-content")).exists(),
        "the sweep collected the orphan once the hold was released"
    );
}

#[test]
fn gc_waits_while_the_store_lock_is_held() {
    let base = temp_dir("gc-store-wait");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    checkpoint_v3(&store, "alpha", &state, b"memory");
    let ready = base.join("ready");
    let release = base.join("release");
    let holder = spawn_lock_holder(
        &store.join("wayside.lock"),
        "exclusive",
        &ready,
        &release,
    );
    wait_until(&ready, "the store lock hold");
    let mut sweep = Command::new(env!("CARGO_BIN_EXE_wayside"))
        .arg("--store")
        .arg(&store)
        .arg("gc")
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    assert!(
        sweep.try_wait().unwrap().is_none(),
        "the sweep finished while the store lock was held"
    );
    release_and_join(holder, &release);
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(status) = sweep.try_wait().unwrap() {
            assert!(status.success(), "the sweep failed: {status}");
            break;
        }
        assert!(Instant::now() < deadline, "the sweep never finished");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn cli_gc_prints_the_summary_line() {
    let base = temp_dir("gc-cli");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    checkpoint_v3(&store, "alpha", &state, b"memory");
    plant_blob(&store, b"orphan-content");
    let out = run_cli(&store, &["gc"]);
    assert_eq!(out.status, 0, "stderr: {}", out.stderr);
    assert_eq!(
        out.stdout,
        "gc examined 3 blobs, kept 2, removed 1 blobs and 0 staging files, reclaimed 14 bytes\n"
    );
}

#[cfg(unix)]
#[test]
fn link_at_the_blobs_lock_refuses_a_v3_write_as_corrupt() {
    let base = temp_dir("blobs-lock-link");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    fs::create_dir_all(&store).unwrap();
    std::os::unix::fs::symlink(base.join("elsewhere"), store.join("wayside-blobs.lock")).unwrap();
    let error = expect_error(checkpoint_with_options(
        &store,
        "alpha",
        &state,
        None,
        Some(b"memory".as_slice()),
        &[],
        IngestSources::default(),
        CheckpointOptions {
            v3: true,
            ..CheckpointOptions::default()
        },
    ));
    match &error {
        Error::Corrupt(message) => {
            assert!(
                message.contains("the blobs lock file") && message.contains("symbolic link"),
                "the refusal names the blobs lock file as a link: {message}"
            );
        }
        other => panic!("a link at the blobs lock must refuse as Corrupt, got {other:?}"),
    }
    // A /1 write takes no second lock, so the same link does
    // not refuse it.
    let env = env_of(&[("K", "V")]);
    checkpoint(&store, "alpha", &state, Some(&env), b"memory").unwrap();
}
