//! The maintenance pins of WS-S4: the dual lock (WS-37),
//! garbage collection (WS-38), pruning and the next_sequence
//! high-water mark (WS-39), and the sessions listing (WS-40).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use wayside::{
    checkpoint, checkpoint_with_options, list_checkpoints, CheckpointOptions, Error,
    IngestSources,
};
mod common;

use common::{expect_error, make_state};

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
