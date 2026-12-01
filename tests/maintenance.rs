//! The maintenance pins of WS-S4: the dual lock (WS-37),
//! garbage collection (WS-38), pruning and the next_sequence
//! high-water mark (WS-39), and the sessions listing (WS-40).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use wayside::{
    checkpoint, checkpoint_with_options, fork, gc, list_checkpoints, list_sessions, prune, show,
    verify_checkpoint, CheckpointOptions, Error, IngestSources, PruneSelection,
};
mod common;

use common::{
    checkpoint_dir, damage_manifest_text, expect_error, make_state, run_cli, sha256_hex,
};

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

fn mark_path(store: &Path, session: &str) -> PathBuf {
    store
        .join("sessions")
        .join(session)
        .join("next_sequence")
}

fn mark_text(store: &Path, session: &str) -> String {
    fs::read_to_string(mark_path(store, session)).unwrap()
}

fn sequences_of(store: &Path, session: &str) -> Vec<i64> {
    list_checkpoints(store, session)
        .unwrap()
        .iter()
        .map(|entry| entry.sequence)
        .collect()
}

fn checkpoint_three(store: &Path, session: &str, state: &Path) {
    let env = env_of(&[("K", "V")]);
    for index in 0..3 {
        checkpoint(store, session, state, Some(&env), b"memory").unwrap();
        let _ = index;
    }
}

#[test]
fn checkpoint_writes_the_mark_and_advances_it() {
    let base = temp_dir("mark-written");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    let env = env_of(&[("K", "V")]);
    checkpoint(&store, "alpha", &state, Some(&env), b"memory").unwrap();
    assert_eq!(mark_text(&store, "alpha"), "2\n");
    checkpoint(&store, "alpha", &state, Some(&env), b"memory").unwrap();
    assert_eq!(mark_text(&store, "alpha"), "3\n");
}

#[test]
fn prune_by_sequence_deletes_exactly_it() {
    let base = temp_dir("prune-sequence");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    checkpoint_three(&store, "alpha", &state);
    let report = prune(&store, "alpha", PruneSelection::Sequence(2)).unwrap();
    assert_eq!(report.removed, vec![2]);
    assert_eq!(sequences_of(&store, "alpha"), vec![1, 3]);
    assert_eq!(
        mark_text(&store, "alpha"),
        "4\n",
        "prune never lowers the mark"
    );
}

#[test]
fn prune_keep_last_keeps_the_newest_counted() {
    let base = temp_dir("prune-keep-last");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    checkpoint_three(&store, "alpha", &state);
    let env = env_of(&[("K", "V")]);
    checkpoint(&store, "alpha", &state, Some(&env), b"memory").unwrap();
    let report = prune(&store, "alpha", PruneSelection::KeepLast(2)).unwrap();
    assert_eq!(report.removed, vec![1, 2]);
    assert_eq!(sequences_of(&store, "alpha"), vec![3, 4]);
    let report = prune(&store, "alpha", PruneSelection::KeepLast(0)).unwrap();
    assert_eq!(report.removed, vec![3, 4]);
    assert_eq!(sequences_of(&store, "alpha"), Vec::<i64>::new());
    assert!(
        store.join("sessions").join("alpha").is_dir(),
        "an emptied session directory stands with its mark"
    );
    assert_eq!(mark_text(&store, "alpha"), "5\n");
}

#[test]
fn checkpoint_after_a_full_prune_continues_past_the_pruned_numbers() {
    let base = temp_dir("prune-then-write");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    checkpoint_three(&store, "alpha", &state);
    prune(&store, "alpha", PruneSelection::KeepLast(0)).unwrap();
    let env = env_of(&[("K", "V")]);
    let written = checkpoint(&store, "alpha", &state, Some(&env), b"memory").unwrap();
    assert_eq!(
        written.sequence, 4,
        "a sequence once published is never assigned again"
    );
    assert_eq!(mark_text(&store, "alpha"), "5\n");
}

#[test]
fn fork_into_an_emptied_session_assigns_from_the_mark() {
    let base = temp_dir("fork-emptied");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    let env = env_of(&[("K", "V")]);
    checkpoint(&store, "alpha", &state, Some(&env), b"memory").unwrap();
    let first = fork(&store, "alpha", 1, "beta").unwrap();
    assert_eq!(first.sequence, 1);
    prune(&store, "beta", PruneSelection::KeepLast(0)).unwrap();
    let second = fork(&store, "alpha", 1, "beta").unwrap();
    assert_eq!(
        second.sequence, 2,
        "the fork assigns from the mark like a checkpoint does"
    );
    let out = run_cli(&store, &["fork", "alpha", "1", "gamma"]);
    assert_eq!(out.status, 0, "stderr: {}", out.stderr);
    prune(&store, "gamma", PruneSelection::KeepLast(0)).unwrap();
    let out = run_cli(&store, &["fork", "alpha", "1", "gamma"]);
    assert_eq!(out.status, 0, "stderr: {}", out.stderr);
    assert_eq!(
        out.stdout,
        "forked session alpha checkpoint 1 to session gamma checkpoint 2\n",
        "the fork line prints the manifest's real sequence"
    );
}

#[test]
fn legacy_store_derives_as_before_and_gains_the_mark() {
    let base = temp_dir("mark-legacy");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    let env = env_of(&[("K", "V")]);
    checkpoint(&store, "alpha", &state, Some(&env), b"memory").unwrap();
    checkpoint(&store, "alpha", &state, Some(&env), b"memory").unwrap();
    // Stand the store as a legacy store, with no mark.
    fs::remove_file(mark_path(&store, "alpha")).unwrap();
    let written = checkpoint(&store, "alpha", &state, Some(&env), b"memory").unwrap();
    assert_eq!(written.sequence, 3, "absence derives exactly as before");
    assert_eq!(mark_text(&store, "alpha"), "4\n");
    // And where prune reaches a legacy session first, it
    // writes the mark at the standing derivation before it
    // deletes anything.
    fs::remove_file(mark_path(&store, "alpha")).unwrap();
    let report = prune(&store, "alpha", PruneSelection::Sequence(1)).unwrap();
    assert_eq!(report.removed, vec![1]);
    assert_eq!(mark_text(&store, "alpha"), "4\n");
    let written = checkpoint(&store, "alpha", &state, Some(&env), b"memory").unwrap();
    assert_eq!(written.sequence, 4);
}

#[test]
fn corrupt_mark_refuses_a_write_naming_the_file() {
    let base = temp_dir("mark-corrupt");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    let env = env_of(&[("K", "V")]);
    checkpoint(&store, "alpha", &state, Some(&env), b"memory").unwrap();
    fs::write(mark_path(&store, "alpha"), b"not a number\n").unwrap();
    let error = expect_error(checkpoint(
        &store,
        "alpha",
        &state,
        Some(&env),
        b"memory",
    ));
    match &error {
        Error::Corrupt(message) => {
            assert!(
                message.contains("next sequence record")
                    && message.contains("not hold a positive integer"),
                "the refusal names the mark and its damage: {message}"
            );
        }
        other => panic!("a corrupt mark must refuse as Corrupt, got {other:?}"),
    }
    let error = expect_error(prune(&store, "alpha", PruneSelection::KeepLast(0)));
    match &error {
        Error::Corrupt(_) => {}
        other => panic!("prune is a writing operation and refuses too, got {other:?}"),
    }
    // Readers never read the mark, so the damage does not
    // reach them.
    assert_eq!(sequences_of(&store, "alpha"), vec![1]);
    show(&store, "alpha", 1).unwrap();
}

#[cfg(unix)]
#[test]
fn linked_mark_refuses_a_write_as_corrupt() {
    let base = temp_dir("mark-linked");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    let env = env_of(&[("K", "V")]);
    checkpoint(&store, "alpha", &state, Some(&env), b"memory").unwrap();
    fs::remove_file(mark_path(&store, "alpha")).unwrap();
    std::os::unix::fs::symlink(base.join("elsewhere"), mark_path(&store, "alpha")).unwrap();
    let error = expect_error(checkpoint(
        &store,
        "alpha",
        &state,
        Some(&env),
        b"memory",
    ));
    match &error {
        Error::Corrupt(message) => {
            assert!(
                message.contains("next sequence record") && message.contains("symbolic link"),
                "the refusal names the mark as a link: {message}"
            );
        }
        other => panic!("a linked mark must refuse as Corrupt, got {other:?}"),
    }
}

#[test]
fn prune_refuses_a_slot_standing_as_a_file_and_deletes_nothing() {
    let base = temp_dir("prune-file-slot");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    let env = env_of(&[("K", "V")]);
    checkpoint(&store, "alpha", &state, Some(&env), b"memory").unwrap();
    checkpoint(&store, "alpha", &state, Some(&env), b"memory").unwrap();
    let slot = checkpoint_dir(&store, "alpha", 2);
    fs::remove_dir_all(&slot).unwrap();
    fs::write(&slot, b"damage").unwrap();
    let error = expect_error(prune(&store, "alpha", PruneSelection::Sequence(2)));
    match &error {
        Error::Corrupt(message) => {
            assert!(
                message.contains("something other than a directory"),
                "the refusal names the slot's standing: {message}"
            );
        }
        other => panic!("a file standing at a slot must refuse as Corrupt, got {other:?}"),
    }
    let error = expect_error(prune(&store, "alpha", PruneSelection::KeepLast(0)));
    match &error {
        Error::Corrupt(_) => {}
        other => panic!("the keep-last form judges the same slot, got {other:?}"),
    }
    assert!(
        checkpoint_dir(&store, "alpha", 1).is_dir(),
        "a refused prune deletes nothing, not even the sound slots"
    );
}

#[test]
fn prune_of_a_damaged_slot_needs_no_manifest() {
    let base = temp_dir("prune-damaged");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    let env = env_of(&[("K", "V")]);
    checkpoint(&store, "alpha", &state, Some(&env), b"memory").unwrap();
    checkpoint(&store, "alpha", &state, Some(&env), b"memory").unwrap();
    damage_manifest_text(&store, "alpha", 2, &|text| {
        text[..text.len() / 2].to_string()
    });
    let report = prune(&store, "alpha", PruneSelection::Sequence(2)).unwrap();
    assert_eq!(report.removed, vec![2]);
    assert_eq!(sequences_of(&store, "alpha"), vec![1]);
}

#[test]
fn prune_by_sequence_of_an_uncounted_sequence_is_the_no_checkpoint_refusal() {
    let base = temp_dir("prune-uncounted");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    let env = env_of(&[("K", "V")]);
    checkpoint(&store, "alpha", &state, Some(&env), b"memory").unwrap();
    let error = expect_error(prune(&store, "alpha", PruneSelection::Sequence(9)));
    match &error {
        Error::NotFound(message) => {
            assert!(
                message.contains("session alpha holds no checkpoint 9"),
                "the standing refusal names the sequence: {message}"
            );
        }
        other => panic!("an uncounted sequence must refuse as NotFound, got {other:?}"),
    }
}

#[test]
fn cli_prune_prints_the_summary_and_refuses_bad_flag_combinations() {
    let base = temp_dir("prune-cli");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    checkpoint_three(&store, "alpha", &state);
    let out = run_cli(&store, &["prune", "alpha", "--keep-last", "1"]);
    assert_eq!(out.status, 0, "stderr: {}", out.stderr);
    assert_eq!(out.stdout, "pruned session alpha checkpoints 1, 2\n");
    let out = run_cli(
        &store,
        &["prune", "alpha", "--sequence", "3", "--keep-last", "1"],
    );
    assert_eq!(out.status, 2);
    assert!(
        out.stderr.contains("not allowed with argument"),
        "both forms refuse at the parser: {}",
        out.stderr
    );
    let out = run_cli(&store, &["prune", "alpha"]);
    assert_eq!(out.status, 2);
    assert!(
        out.stderr
            .contains("one of the arguments --sequence --keep-last is required"),
        "neither form refuses at the parser: {}",
        out.stderr
    );
    let out = run_cli(&store, &["prune", "alpha", "--keep-last", "-1"]);
    assert_ne!(out.status, 0);
    assert!(
        out.stderr.contains("invalid keep-last"),
        "a negative keep-last refuses in the InvalidName family: {}",
        out.stderr
    );
    let out = run_cli(&store, &["prune", "alpha", "--sequence", "3"]);
    assert_eq!(out.status, 0, "stderr: {}", out.stderr);
    assert_eq!(out.stdout, "pruned session alpha checkpoints 3\n");
}

#[test]
fn sessions_lists_in_name_order_with_counts_and_newest() {
    let base = temp_dir("sessions-list");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    let env = env_of(&[("K", "V")]);
    checkpoint(&store, "beta", &state, Some(&env), b"memory").unwrap();
    checkpoint(&store, "beta", &state, Some(&env), b"memory").unwrap();
    checkpoint(&store, "alpha", &state, Some(&env), b"memory").unwrap();
    checkpoint(&store, "gamma", &state, Some(&env), b"memory").unwrap();
    checkpoint(&store, "gamma", &state, Some(&env), b"memory").unwrap();
    checkpoint(&store, "gamma", &state, Some(&env), b"memory").unwrap();
    let listed = list_sessions(&store).unwrap();
    let summary: Vec<(&str, u64, Option<i64>)> = listed
        .iter()
        .map(|info| (info.name.as_str(), info.count, info.newest))
        .collect();
    assert_eq!(
        summary,
        vec![
            ("alpha", 1, Some(1)),
            ("beta", 2, Some(2)),
            ("gamma", 3, Some(3))
        ]
    );
    let out = run_cli(&store, &["sessions"]);
    assert_eq!(out.status, 0, "stderr: {}", out.stderr);
    assert_eq!(out.stdout, "alpha 1 1\nbeta 2 2\ngamma 3 3\n");
}

#[test]
fn sessions_prints_an_emptied_session_with_a_zero_count() {
    let base = temp_dir("sessions-emptied");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    let env = env_of(&[("K", "V")]);
    checkpoint(&store, "alpha", &state, Some(&env), b"memory").unwrap();
    prune(&store, "alpha", PruneSelection::KeepLast(0)).unwrap();
    let listed = list_sessions(&store).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].count, 0);
    assert_eq!(listed[0].newest, None);
    let out = run_cli(&store, &["sessions"]);
    assert_eq!(out.status, 0, "stderr: {}", out.stderr);
    assert_eq!(out.stdout, "alpha 0\n");
}

#[test]
fn sessions_survives_a_damaged_manifest() {
    let base = temp_dir("sessions-damaged");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    let env = env_of(&[("K", "V")]);
    checkpoint(&store, "alpha", &state, Some(&env), b"memory").unwrap();
    checkpoint(&store, "alpha", &state, Some(&env), b"memory").unwrap();
    damage_manifest_text(&store, "alpha", 2, &|text| {
        text[..text.len() / 2].to_string()
    });
    let listed = list_sessions(&store).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(
        listed[0].count, 2,
        "the count comes from the slots alone, no manifest loaded"
    );
    assert_eq!(listed[0].newest, Some(2));
}

#[test]
fn sessions_refuses_an_invalidly_named_directory_and_ignores_files() {
    let base = temp_dir("sessions-census");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    let env = env_of(&[("K", "V")]);
    checkpoint(&store, "alpha", &state, Some(&env), b"memory").unwrap();
    let sessions_dir = store.join("sessions");
    fs::write(sessions_dir.join("notes.txt"), b"foreign").unwrap();
    let listed = list_sessions(&store).unwrap();
    assert_eq!(listed.len(), 1, "a foreign file is ignored, not listed");
    fs::create_dir_all(sessions_dir.join("not a session")).unwrap();
    let error = expect_error(list_sessions(&store));
    match &error {
        Error::Corrupt(message) => {
            assert!(
                message.contains("not a session") && message.contains("corrupt"),
                "the refusal names the directory as corrupt store state: {message}"
            );
        }
        other => panic!("an invalidly named directory must refuse as Corrupt, got {other:?}"),
    }
    // The sweep shares the census and refuses the same way,
    // once blobs stand and the sweep has a live set to build.
    checkpoint_v3(&store, "beta", &state, b"memory");
    let error = expect_error(gc(&store, false));
    match &error {
        Error::Corrupt(_) => {}
        other => panic!("gc shares the census refusal, got {other:?}"),
    }
}

#[test]
fn sessions_on_a_missing_store_root_is_not_found() {
    let base = temp_dir("sessions-missing");
    let store = base.join("no-such-store");
    let error = expect_error(list_sessions(&store));
    match &error {
        Error::NotFound(message) => {
            assert!(
                message.contains("does not stand"),
                "the refusal is the NotFound family: {message}"
            );
        }
        other => panic!("a missing store root must refuse as NotFound, got {other:?}"),
    }
    let out = run_cli(&store, &["sessions"]);
    assert_ne!(out.status, 0);
}

#[test]
fn sessions_on_a_store_with_no_sessions_lists_nothing() {
    let base = temp_dir("sessions-empty");
    let store = base.join("store");
    fs::create_dir_all(&store).unwrap();
    assert!(list_sessions(&store).unwrap().is_empty());
    let out = run_cli(&store, &["sessions"]);
    assert_eq!(out.status, 0, "stderr: {}", out.stderr);
    assert_eq!(out.stdout, "");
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
