//! The Round 4 pins: declared database bundles under
//! WS-11 to WS-19 of CONTRACT.md.
//!
//! Every fixture is synthetic and built inside the test that
//! uses it. Bundle changes between the two readings of a
//! capture are staged through the state tree reader seam, so
//! every consistency refusal is deterministic. The frozen
//! database-snapshot store at the bottom was written by this
//! slice's own command line, and it stands beside the five
//! frozen Python stores of the port as the fixed record a
//! later reader change must keep reading.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use sha2::{Digest, Sha256};
use wayside::{
    checkpoint, checkpoint_with_databases, checkpoint_with_databases_and_reader,
    compare_checkpoints, fork, list_checkpoints, restore, rewind, show, verify_checkpoint,
    verify_checkpoint_strict, DatabaseStanding, Error, StateTreeReader, BUNDLE_BOUND,
};
mod common;

use common::{
    checkpoint_dir, copy_tree, damage_manifest_json, damage_manifest_text, declare, expect_error,
    fixture_root, hash_tree, make_state, manifest_path, run_cli, sha256_hex, tree_bytes, tree_dirs,
    EMPTY_SHA256,
};

fn temp_dir(tag: &str) -> PathBuf {
    common::temp_dir("wayside-db-test", tag)
}

fn make_sparse_state(base: &Path, rel: &str, size: u64) -> PathBuf {
    let state = base.to_path_buf();
    std::fs::create_dir_all(&state).unwrap();
    let path = state.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(size).unwrap();
    drop(file);
    state
}

/// A database checkpoint with no env pairs and an empty
/// memory document, the shape most pins drive.
fn db_checkpoint(
    store: &Path,
    session: &str,
    state: &Path,
    databases: &[&str],
) -> wayside::Result<wayside::Manifest> {
    checkpoint_with_databases(store, session, state, None, b"", &declare(databases))
}

fn flip_first_byte(path: &Path) {
    let mut bytes = std::fs::read(path).unwrap();
    bytes[0] ^= 0xff;
    std::fs::write(path, &bytes).unwrap();
}

// WS-11, the declaration.

#[test]
fn declared_database_is_recorded_with_its_bundle() {
    let base = temp_dir("declared");
    let store = base.join("store");
    let main_bytes: &[u8] = b"synthetic database main bytes";
    let wal_bytes: &[u8] = b"synthetic wal bytes";
    let state = make_state(
        &base.join("state"),
        &[
            ("notes.txt", b"synthetic notes"),
            ("data/app.db", main_bytes),
            ("data/app.db-wal", wal_bytes),
        ],
    );
    let manifest = db_checkpoint(&store, "alpha", &state, &["data/app.db"]).unwrap();
    assert_eq!(manifest.format, "wayside-checkpoint/2");
    let file_paths: Vec<&str> = manifest
        .files
        .iter()
        .map(|entry| entry.path.as_str())
        .collect();
    assert_eq!(file_paths, ["notes.txt"]);
    assert_eq!(manifest.databases.len(), 1);
    let database = &manifest.databases[0];
    assert_eq!(database.path, "data/app.db");
    let member_paths: Vec<&str> = database
        .members
        .iter()
        .map(|member| member.path.as_str())
        .collect();
    assert_eq!(member_paths, ["data/app.db", "data/app.db-wal"]);
    assert_eq!(database.members[0].sha256, sha256_hex(main_bytes));
    assert_eq!(database.members[0].size, main_bytes.len() as i128);
    assert_eq!(database.members[1].sha256, sha256_hex(wal_bytes));
    assert_eq!(database.members[1].size, wal_bytes.len() as i128);
    let mut joined = main_bytes.to_vec();
    joined.extend_from_slice(wal_bytes);
    assert_eq!(database.bundle_sha256, sha256_hex(&joined));
    // The payload bytes stand once, in the files area at the
    // member's relative path.
    let stored_wal = std::fs::read(
        checkpoint_dir(&store, "alpha", 1)
            .join("files")
            .join("data/app.db-wal"),
    )
    .unwrap();
    assert_eq!(stored_wal, wal_bytes);
    // And the manifest reads back identical to the one returned.
    assert_eq!(show(&store, "alpha", 1).unwrap(), manifest);
}

#[test]
fn declaring_the_same_path_twice_is_refused() {
    let base = temp_dir("declared-twice");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("app.db", b"synthetic database")]);
    db_checkpoint(&store, "alpha", &state, &[]).unwrap();
    let error = expect_error(db_checkpoint(
        &store,
        "alpha",
        &state,
        &["app.db", "app.db"],
    ));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error.message().contains("app.db is declared twice"),
        "{}",
        error.message()
    );
    // Nothing was published and the sequence stands where it
    // stood, so the next sound checkpoint takes sequence 2.
    let listed = list_checkpoints(&store, "alpha").unwrap();
    assert_eq!(listed.len(), 1);
    let next = db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    assert_eq!(next.sequence, 2);
}

#[test]
fn declaring_a_sidecar_of_a_declared_path_is_refused() {
    let base = temp_dir("declared-sidecar");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[
            ("data/app.db", b"synthetic database"),
            ("data/app.db-wal", b"synthetic wal"),
        ],
    );
    let error = expect_error(db_checkpoint(
        &store,
        "alpha",
        &state,
        &["data/app.db-wal", "data/app.db"],
    ));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error.message().contains("data/app.db-wal")
            && error
                .message()
                .contains("sidecar of the declared database path data/app.db"),
        "{}",
        error.message()
    );
    assert_eq!(
        expect_error(list_checkpoints(&store, "alpha")).message(),
        format!("session alpha is not in the store at {}", store.display()).as_str()
    );
}

#[test]
fn declaring_a_reserved_name_is_refused() {
    let base = temp_dir("declared-reserved");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("app.db", b"synthetic database")]);
    let error = expect_error(db_checkpoint(&store, "alpha", &state, &["wayside.env"]));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error.message().contains("wayside.env") && error.message().contains("restore writes"),
        "{}",
        error.message()
    );
}

#[test]
fn declaring_a_path_with_a_parent_reference_is_refused() {
    let base = temp_dir("declared-parent");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("app.db", b"synthetic database")]);
    let error = expect_error(db_checkpoint(&store, "alpha", &state, &["../outside.db"]));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error.message().contains("not a safe relative path"),
        "{}",
        error.message()
    );
    let error = expect_error(db_checkpoint(&store, "alpha", &state, &["/abs.db"]));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    let error = expect_error(db_checkpoint(&store, "alpha", &state, &["a\\b.db"]));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
}

#[test]
fn declaring_a_path_that_names_nothing_standing_is_refused() {
    let base = temp_dir("declared-missing");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("app.db", b"synthetic database")]);
    let error = expect_error(db_checkpoint(&store, "alpha", &state, &["data/missing.db"]));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error.message().contains("data/missing.db")
            && error
                .message()
                .contains("does not name a regular file standing"),
        "{}",
        error.message()
    );
}

#[test]
fn declaring_a_directory_as_a_database_is_refused() {
    let base = temp_dir("declared-directory");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("data/inner.txt", b"synthetic inner")],
    );
    let error = expect_error(db_checkpoint(&store, "alpha", &state, &["data"]));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error.message().contains("data")
            && error
                .message()
                .contains("does not name a regular file standing"),
        "{}",
        error.message()
    );
}

#[cfg(unix)]
#[test]
fn declaring_a_link_as_a_database_is_refused() {
    let base = temp_dir("declared-link");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("real.db", b"synthetic database")]);
    std::os::unix::fs::symlink(state.join("real.db"), state.join("linked.db")).unwrap();
    let error = expect_error(db_checkpoint(&store, "alpha", &state, &["linked.db"]));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error.message().contains("symbolic link at linked.db"),
        "{}",
        error.message()
    );
}

// WS-12, the bundle and the opacity of the bytes.

#[test]
fn bundle_with_both_companions_records_three_members() {
    let base = temp_dir("bundle-both");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[
            ("app.db", b"main"),
            ("app.db-wal", b"wal"),
            ("app.db-journal", b"journal"),
        ],
    );
    let manifest = db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    let member_paths: Vec<&str> = manifest.databases[0]
        .members
        .iter()
        .map(|member| member.path.as_str())
        .collect();
    assert_eq!(member_paths, ["app.db", "app.db-wal", "app.db-journal"]);
    assert!(manifest.files.is_empty());
}

#[test]
fn bundle_without_companions_records_the_main_file_alone() {
    let base = temp_dir("bundle-alone");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("app.db", b"main")]);
    let manifest = db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    assert_eq!(manifest.databases[0].members.len(), 1);
    assert_eq!(manifest.databases[0].members[0].path, "app.db");
    assert_eq!(manifest.databases[0].bundle_sha256, sha256_hex(b"main"));
}

#[test]
fn bundle_with_each_companion_alone() {
    let base = temp_dir("bundle-each");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[
            ("one.db", b"one main"),
            ("one.db-wal", b"one wal"),
            ("two.db", b"two main"),
            ("two.db-journal", b"two journal"),
        ],
    );
    // Declared out of order, and the record stands in path order.
    let manifest = db_checkpoint(&store, "alpha", &state, &["two.db", "one.db"]).unwrap();
    assert_eq!(manifest.databases.len(), 2);
    assert_eq!(manifest.databases[0].path, "one.db");
    let one_paths: Vec<&str> = manifest.databases[0]
        .members
        .iter()
        .map(|member| member.path.as_str())
        .collect();
    assert_eq!(one_paths, ["one.db", "one.db-wal"]);
    assert_eq!(manifest.databases[1].path, "two.db");
    let two_paths: Vec<&str> = manifest.databases[1]
        .members
        .iter()
        .map(|member| member.path.as_str())
        .collect();
    assert_eq!(two_paths, ["two.db", "two.db-journal"]);
}

#[test]
fn journal_only_bundle_reads_back_through_show_verify_and_restore() {
    let base = temp_dir("bundle-journal-only");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[
            ("app.db", b"main bytes"),
            ("app.db-journal", b"journal bytes"),
        ],
    );
    let manifest = db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    let member_paths: Vec<&str> = manifest.databases[0]
        .members
        .iter()
        .map(|member| member.path.as_str())
        .collect();
    assert_eq!(member_paths, ["app.db", "app.db-journal"]);
    assert_eq!(show(&store, "alpha", 1).unwrap(), manifest);
    verify_checkpoint(&store, "alpha", 1).unwrap();
    let target = base.join("target");
    restore(&store, "alpha", 1, &target).unwrap();
    assert_eq!(std::fs::read(target.join("app.db")).unwrap(), b"main bytes");
    assert_eq!(
        std::fs::read(target.join("app.db-journal")).unwrap(),
        b"journal bytes"
    );
    assert!(!target.join("app.db-wal").exists());
}

#[test]
fn shm_companion_appears_nowhere_in_the_recording() {
    let base = temp_dir("bundle-shm");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[
            ("app.db", b"main"),
            ("app.db-wal", b"wal"),
            ("app.db-shm", b"shared memory index bytes"),
            ("plain.txt", b"plain"),
        ],
    );
    let manifest = db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    let recorded: Vec<&str> = manifest
        .files
        .iter()
        .map(|entry| entry.path.as_str())
        .chain(
            manifest.databases[0]
                .members
                .iter()
                .map(|member| member.path.as_str()),
        )
        .collect();
    assert!(!recorded.contains(&"app.db-shm"), "{recorded:?}");
    let stored_text = std::fs::read_to_string(manifest_path(&store, "alpha", 1)).unwrap();
    assert!(!stored_text.contains("app.db-shm"), "{stored_text}");
    let target = base.join("target");
    restore(&store, "alpha", 1, &target).unwrap();
    assert!(!target.join("app.db-shm").exists());
    assert_eq!(std::fs::read(target.join("app.db")).unwrap(), b"main");
    assert_eq!(std::fs::read(target.join("app.db-wal")).unwrap(), b"wal");
    assert_eq!(std::fs::read(target.join("plain.txt")).unwrap(), b"plain");
}

#[test]
fn sidecar_of_an_undeclared_main_file_rides_as_an_ordinary_file() {
    let base = temp_dir("undeclared-sidecar");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("other.db-wal", b"orphan wal bytes")],
    );
    let manifest = checkpoint(&store, "alpha", &state, None, b"").unwrap();
    assert_eq!(manifest.format, "wayside-checkpoint/1");
    let file_paths: Vec<&str> = manifest
        .files
        .iter()
        .map(|entry| entry.path.as_str())
        .collect();
    assert_eq!(file_paths, ["other.db-wal"]);
    let target = base.join("target");
    restore(&store, "alpha", 1, &target).unwrap();
    assert_eq!(
        std::fs::read(target.join("other.db-wal")).unwrap(),
        b"orphan wal bytes"
    );
}

#[test]
fn arbitrary_bytes_are_captured_and_restored_byte_for_byte() {
    let base = temp_dir("opaque-pattern");
    let store = base.join("store");
    let pattern: Vec<u8> = (0..4096).map(|index| (index % 251) as u8).collect();
    let state = make_state(&base.join("state"), &[("blob.db", &pattern)]);
    let manifest = db_checkpoint(&store, "alpha", &state, &["blob.db"]).unwrap();
    assert_eq!(
        manifest.databases[0].members[0].sha256,
        sha256_hex(&pattern)
    );
    let target = base.join("target");
    restore(&store, "alpha", 1, &target).unwrap();
    assert_eq!(std::fs::read(target.join("blob.db")).unwrap(), pattern);
}

#[test]
fn database_header_bytes_are_captured_and_restored_byte_for_byte() {
    let base = temp_dir("opaque-header");
    let store = base.join("store");
    let mut bytes = b"SQLite format 3\0".to_vec();
    bytes.extend((0..1024).map(|index| (index % 253) as u8));
    let state = make_state(&base.join("state"), &[("real.db", &bytes)]);
    let manifest = db_checkpoint(&store, "alpha", &state, &["real.db"]).unwrap();
    assert_eq!(manifest.databases[0].members[0].sha256, sha256_hex(&bytes));
    let target = base.join("target");
    restore(&store, "alpha", 1, &target).unwrap();
    assert_eq!(std::fs::read(target.join("real.db")).unwrap(), bytes);
}

// WS-13, the consistency proof at capture.

#[test]
fn still_bundle_publishes_with_manifest_hashes_of_the_source_bytes() {
    let base = temp_dir("still-bundle");
    let store = base.join("store");
    let main_bytes: &[u8] = b"still main bytes";
    let wal_bytes: &[u8] = b"still wal bytes";
    let journal_bytes: &[u8] = b"still journal bytes";
    let state = make_state(
        &base.join("state"),
        &[
            ("app.db", main_bytes),
            ("app.db-wal", wal_bytes),
            ("app.db-journal", journal_bytes),
        ],
    );
    let manifest = db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    let database = &manifest.databases[0];
    for (member, bytes) in database
        .members
        .iter()
        .zip([main_bytes, wal_bytes, journal_bytes])
    {
        assert_eq!(member.sha256, sha256_hex(bytes));
        assert_eq!(member.size, bytes.len() as i128);
        let stored = std::fs::read(
            checkpoint_dir(&store, "alpha", 1)
                .join("files")
                .join(&member.path),
        )
        .unwrap();
        assert_eq!(stored, bytes);
    }
    let mut joined = main_bytes.to_vec();
    joined.extend_from_slice(wal_bytes);
    joined.extend_from_slice(journal_bytes);
    assert_eq!(database.bundle_sha256, sha256_hex(&joined));
}

fn changed_refusal(store: &Path, state: &Path, reader: StateTreeReader) -> Error {
    expect_error(checkpoint_with_databases_and_reader(
        store,
        "alpha",
        state,
        None,
        b"",
        &declare(&["data/app.db"]),
        &reader,
    ))
}

fn staged_state(base: &Path) -> PathBuf {
    make_state(
        &base.join("state"),
        &[
            ("data/app.db", b"staged main bytes"),
            ("data/app.db-wal", b"staged wal bytes"),
        ],
    )
}

#[test]
fn member_bytes_changing_between_readings_is_refused() {
    let base = temp_dir("changed-bytes");
    let store = base.join("store");
    let state = staged_state(&base);
    let reader = StateTreeReader::altering_bytes_on_second_read(
        &state.join("data/app.db-wal"),
        b"changed wal bytes".to_vec(),
    );
    let error = changed_refusal(&store, &state, reader);
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error.message().contains("data/app.db")
            && error.message().contains("changed during capture"),
        "{}",
        error.message()
    );
    // Nothing was published and no sequence was consumed.
    let next = db_checkpoint(&store, "alpha", &state, &["data/app.db"]).unwrap();
    assert_eq!(next.sequence, 1);
}

#[test]
fn member_size_changing_between_readings_is_refused() {
    let base = temp_dir("changed-size");
    let store = base.join("store");
    let state = staged_state(&base);
    let reader = StateTreeReader::altering_bytes_on_second_read(
        &state.join("data/app.db"),
        b"staged main bytes, grown by a tail".to_vec(),
    );
    let error = changed_refusal(&store, &state, reader);
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error.message().contains("changed during capture"),
        "{}",
        error.message()
    );
    let next = db_checkpoint(&store, "alpha", &state, &["data/app.db"]).unwrap();
    assert_eq!(next.sequence, 1);
}

#[test]
fn member_vanishing_between_readings_is_refused() {
    let base = temp_dir("changed-vanish");
    let store = base.join("store");
    let state = staged_state(&base);
    let reader = StateTreeReader::dropping_on_second_read(&state.join("data/app.db"));
    let error = changed_refusal(&store, &state, reader);
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error.message().contains("data/app.db")
            && error.message().contains("changed during capture"),
        "{}",
        error.message()
    );
    let next = db_checkpoint(&store, "alpha", &state, &["data/app.db"]).unwrap();
    assert_eq!(next.sequence, 1);
}

#[test]
fn sidecar_appearing_between_readings_is_refused() {
    let base = temp_dir("changed-appear");
    let store = base.join("store");
    let state = staged_state(&base);
    let reader = StateTreeReader::appearing_on_second_probe(&state.join("data/app.db-journal"), 12);
    let error = changed_refusal(&store, &state, reader);
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error.message().contains("data/app.db")
            && error.message().contains("changed during capture"),
        "{}",
        error.message()
    );
    let next = db_checkpoint(&store, "alpha", &state, &["data/app.db"]).unwrap();
    assert_eq!(next.sequence, 1);
}

#[test]
fn sidecar_disappearing_between_readings_is_refused() {
    let base = temp_dir("changed-disappear");
    let store = base.join("store");
    let state = staged_state(&base);
    let reader = StateTreeReader::vanishing_on_second_probe(&state.join("data/app.db-wal"));
    let error = changed_refusal(&store, &state, reader);
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error.message().contains("data/app.db")
            && error.message().contains("changed during capture"),
        "{}",
        error.message()
    );
    let next = db_checkpoint(&store, "alpha", &state, &["data/app.db"]).unwrap();
    assert_eq!(next.sequence, 1);
}

#[test]
fn main_member_probe_reporting_past_the_bound_is_refused_at_the_bound() {
    // WS-A3: every member is length probed before it is read,
    // the main member included, and the probed size is judged
    // against the bound before the read begins. The staged
    // probe reports the bound plus one for the main member at
    // the second pass while the file on disk stays small, so
    // only the probe judgement can refuse this capture. On
    // the code this pin was written against, the main member
    // was never probed, its staged standing never fired, and
    // the capture succeeded.
    let base = temp_dir("bound-main-probe");
    let store = base.join("store");
    let state = staged_state(&base);
    let reader =
        StateTreeReader::appearing_on_second_probe(&state.join("data/app.db"), BUNDLE_BOUND + 1);
    let error = expect_error(checkpoint_with_databases_and_reader(
        &store,
        "alpha",
        &state,
        None,
        b"",
        &declare(&["data/app.db"]),
        &reader,
    ));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error.message().contains("sums past the bundle bound"),
        "{}",
        error.message()
    );
    let next = db_checkpoint(&store, "alpha", &state, &["data/app.db"]).unwrap();
    assert_eq!(next.sequence, 1);
}

#[test]
fn sidecar_probe_reporting_past_the_bound_is_refused_at_the_bound() {
    // WS-A3: a sidecar's probed size is judged, not discarded.
    // The staged probe reports the bound plus one for the
    // standing wal at the second pass while the file on disk
    // stays small. On the code this pin was written against,
    // the probe judged standing only and the capture
    // succeeded on the small bytes actually read.
    let base = temp_dir("bound-wal-probe");
    let store = base.join("store");
    let state = staged_state(&base);
    let reader = StateTreeReader::appearing_on_second_probe(
        &state.join("data/app.db-wal"),
        BUNDLE_BOUND + 1,
    );
    let error = expect_error(checkpoint_with_databases_and_reader(
        &store,
        "alpha",
        &state,
        None,
        b"",
        &declare(&["data/app.db"]),
        &reader,
    ));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error.message().contains("sums past the bundle bound"),
        "{}",
        error.message()
    );
    let next = db_checkpoint(&store, "alpha", &state, &["data/app.db"]).unwrap();
    assert_eq!(next.sequence, 1);
}

#[test]
fn main_member_vanishing_at_its_probe_is_refused_as_changed() {
    // WS-A3: a probe that reports the main member absent
    // refuses the reading as changed during capture, the
    // refusal the failed read produced when the main member
    // was reached only through its read. On the code this
    // pin was written against, the main member was never
    // probed, the staged vanishing never fired, and the
    // capture succeeded.
    let base = temp_dir("changed-main-probe-vanish");
    let store = base.join("store");
    let state = staged_state(&base);
    let reader = StateTreeReader::vanishing_on_second_probe(&state.join("data/app.db"));
    let error = changed_refusal(&store, &state, reader);
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(
        error.message().contains("changed during capture"),
        "{}",
        error.message()
    );
    let next = db_checkpoint(&store, "alpha", &state, &["data/app.db"]).unwrap();
    assert_eq!(next.sequence, 1);
}

/// The worker mode of the parallel database writers pin.
/// Spawned by the pin below as a separate process with the
/// WAYSIDE_DB_WORKER_ variables set, and run by the suite without
/// them it returns at once and asserts nothing.
#[test]
fn database_parallel_worker_entry() {
    let Ok(store) = std::env::var("WAYSIDE_DB_WORKER_STORE") else {
        return;
    };
    let session = std::env::var("WAYSIDE_DB_WORKER_SESSION").unwrap();
    let state = std::env::var("WAYSIDE_DB_WORKER_STATE").unwrap();
    let count: usize = std::env::var("WAYSIDE_DB_WORKER_COUNT")
        .unwrap()
        .parse()
        .unwrap();
    for _ in 0..count {
        db_checkpoint(
            Path::new(&store),
            &session,
            Path::new(&state),
            &["data/app.db"],
        )
        .unwrap();
    }
}

#[test]
fn parallel_writers_declaring_the_same_bundle_keep_the_sequence_gapless() {
    let base = temp_dir("parallel-databases");
    let store = base.join("store");
    let workers = 8;
    let each = 3;
    let exe = std::env::current_exe().unwrap();
    let mut children: Vec<Child> = Vec::new();
    for index in 0..workers {
        let state = make_state(
            &base.join(format!("state{index}")),
            &[
                ("data/app.db", b"parallel main bytes"),
                ("data/app.db-wal", b"parallel wal bytes"),
            ],
        );
        let child = Command::new(&exe)
            .arg("database_parallel_worker_entry")
            .arg("--exact")
            .arg("--nocapture")
            .env("WAYSIDE_DB_WORKER_STORE", &store)
            .env("WAYSIDE_DB_WORKER_SESSION", "alpha")
            .env("WAYSIDE_DB_WORKER_STATE", &state)
            .env("WAYSIDE_DB_WORKER_COUNT", each.to_string())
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
        let manifest = show(&store, "alpha", sequence).unwrap();
        assert_eq!(manifest.format, "wayside-checkpoint/2");
        assert_eq!(manifest.databases.len(), 1);
    }
}

// WS-14, the bundle size bound.

#[test]
fn bundle_at_exactly_the_bound_is_captured() {
    let base = temp_dir("bound-exact");
    let store = base.join("store");
    let state = make_sparse_state(&base.join("state"), "app.db", BUNDLE_BOUND);
    let manifest = db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    assert_eq!(manifest.databases[0].members[0].size, BUNDLE_BOUND as i128);
    // The recorded hash is the hash of the sparse source
    // bytes, computed here by streaming the file in chunks.
    let mut hasher = Sha256::new();
    let mut source = std::fs::File::open(state.join("app.db")).unwrap();
    let mut buffer = [0u8; 65536];
    loop {
        let read = std::io::Read::read(&mut source, &mut buffer).unwrap();
        if read == 0 {
            break;
        }
        Digest::update(&mut hasher, &buffer[..read]);
    }
    let expected: String = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(manifest.databases[0].members[0].sha256, expected);
    verify_checkpoint(&store, "alpha", 1).unwrap();
}

#[test]
fn bundle_one_byte_past_the_bound_is_refused_at_validation() {
    let base = temp_dir("bound-past");
    let store = base.join("store");
    let state = make_sparse_state(&base.join("state"), "app.db", BUNDLE_BOUND + 1);
    let error = expect_error(db_checkpoint(&store, "alpha", &state, &["app.db"]));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(error.message().contains("268435456"), "{}", error.message());
    assert!(matches!(
        expect_error(list_checkpoints(&store, "alpha")),
        Error::NotFound(_)
    ));
}

#[test]
fn bundle_growing_past_the_bound_during_the_copy_is_refused() {
    let base = temp_dir("bound-growth");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("app.db", b"small main bytes")]);
    let reader = StateTreeReader::serving_bytes(
        &state.join("app.db"),
        vec![7u8; (BUNDLE_BOUND + 1) as usize],
    );
    let error = expect_error(checkpoint_with_databases_and_reader(
        &store,
        "alpha",
        &state,
        None,
        b"",
        &declare(&["app.db"]),
        &reader,
    ));
    assert!(matches!(error, Error::Wayside(_)), "{error:?}");
    assert!(error.message().contains("268435456"), "{}", error.message());
    assert!(matches!(
        expect_error(list_checkpoints(&store, "alpha")),
        Error::NotFound(_)
    ));
}

// WS-15, the successor format.

#[test]
fn checkpoint_without_databases_is_written_as_format_1() {
    let base = temp_dir("format-plain");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("app.db", b"unrecorded as a database")],
    );
    let manifest = checkpoint(&store, "alpha", &state, None, b"").unwrap();
    assert_eq!(manifest.format, "wayside-checkpoint/1");
    assert!(manifest.databases.is_empty());
    let text = std::fs::read_to_string(manifest_path(&store, "alpha", 1)).unwrap();
    assert!(!text.contains("databases"), "{text}");
}

#[test]
fn v2_manifest_reads_back_field_by_field() {
    let base = temp_dir("format-fields");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[
            ("data/app.db", b"field main"),
            ("data/app.db-journal", b"field journal"),
        ],
    );
    db_checkpoint(&store, "alpha", &state, &["data/app.db"]).unwrap();
    let text = std::fs::read_to_string(manifest_path(&store, "alpha", 1)).unwrap();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    let mut top_keys: Vec<&str> = value
        .as_object()
        .unwrap()
        .keys()
        .map(|key| key.as_str())
        .collect();
    top_keys.sort();
    assert_eq!(
        top_keys,
        [
            "created_at",
            "databases",
            "env",
            "files",
            "format",
            "memory",
            "sequence",
            "session"
        ]
    );
    assert_eq!(value["format"], "wayside-checkpoint/2");
    let database = &value["databases"][0];
    let mut database_keys: Vec<&str> = database
        .as_object()
        .unwrap()
        .keys()
        .map(|key| key.as_str())
        .collect();
    database_keys.sort();
    assert_eq!(database_keys, ["bundle_sha256", "members", "path"]);
    assert_eq!(database["path"], "data/app.db");
    let members = database["members"].as_array().unwrap();
    assert_eq!(members.len(), 2);
    for member in members {
        let mut member_keys: Vec<&str> = member
            .as_object()
            .unwrap()
            .keys()
            .map(|key| key.as_str())
            .collect();
        member_keys.sort();
        assert_eq!(member_keys, ["path", "sha256", "size"]);
    }
    assert_eq!(members[0]["path"], "data/app.db");
    assert_eq!(members[1]["path"], "data/app.db-journal");
}

#[test]
fn v2_manifest_bytes_match_the_recorded_layout() {
    let base = temp_dir("format-bytes");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("app.db", b"db-bytes"), ("app.db-wal", b"wal-bytes")],
    );
    let manifest = db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    let main_sha = sha256_hex(b"db-bytes");
    let wal_sha = sha256_hex(b"wal-bytes");
    let bundle_sha = sha256_hex(b"db-byteswal-bytes");
    let expected = format!(
        "{{\n  \"created_at\": \"{}\",\n  \"databases\": [\n    {{\n      \"bundle_sha256\": \"{bundle_sha}\",\n      \"members\": [\n        {{\n          \"path\": \"app.db\",\n          \"sha256\": \"{main_sha}\",\n          \"size\": 8\n        }},\n        {{\n          \"path\": \"app.db-wal\",\n          \"sha256\": \"{wal_sha}\",\n          \"size\": 9\n        }}\n      ],\n      \"path\": \"app.db\"\n    }}\n  ],\n  \"env\": {{}},\n  \"files\": [],\n  \"format\": \"wayside-checkpoint/2\",\n  \"memory\": {{\n    \"sha256\": \"{EMPTY_SHA256}\",\n    \"size\": 0\n  }},\n  \"sequence\": 1,\n  \"session\": \"alpha\"\n}}\n",
        manifest.created_at
    );
    let stored = std::fs::read_to_string(manifest_path(&store, "alpha", 1)).unwrap();
    assert_eq!(stored, expected);
    assert_eq!(format!("{}\n", wayside::render_manifest(&manifest)), stored);
}

#[test]
fn hand_built_both_empty_v2_manifest_renders_as_format_1() {
    // WS-21 writes a checkpoint as /2 exactly when it declares
    // a database or records a directory, and as /1 otherwise,
    // so the renderer renders a hand built /2 value with both
    // lists empty as the /1 rendering of the same value, the
    // only rendering of that content the reader accepts.
    let build = |format: &str| wayside::Manifest {
        format: format.to_string(),
        session: "alpha".to_string(),
        sequence: 1,
        created_at: "2026-11-02T10:00:00+00:00".to_string(),
        env: BTreeMap::new(),
        memory: wayside::MemoryEntry {
            sha256: EMPTY_SHA256.to_string(),
            size: 0,
        },
        files: Vec::new(),
        databases: Vec::new(),
        directories: Vec::new(),
        lease_epoch: None,
        note: None,
        forked_from: None,
    };
    let rendered = wayside::render_manifest(&build("wayside-checkpoint/2"));
    assert_eq!(
        rendered,
        wayside::render_manifest(&build("wayside-checkpoint/1"))
    );
    assert!(
        rendered.contains("\"format\": \"wayside-checkpoint/1\""),
        "{rendered}"
    );
    assert!(!rendered.contains("\"databases\""), "{rendered}");
    assert!(!rendered.contains("\"directories\""), "{rendered}");
    // And the rendered bytes are ones the reader accepts:
    // staged as the manifest of a real checkpoint directory,
    // they read back as the /1 manifest of the same content.
    let base = temp_dir("render-both-empty");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("notes.txt", b"plain bytes")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    std::fs::write(manifest_path(&store, "alpha", 1), format!("{rendered}\n")).unwrap();
    let shown = show(&store, "alpha", 1).unwrap();
    assert_eq!(shown, build("wayside-checkpoint/1"));
}

#[test]
fn hand_built_format_1_manifest_with_a_database_renders_the_field_at_format_2() {
    // WS-A14: the rendering is derived from the content
    // throughout, so a hand built /1 value carrying a database
    // renders as the /2 rendering of the same value, the
    // databases field standing, where the format gated
    // rendering dropped the field the value carries and
    // rendered the /1 format line over it.
    let build = |format: &str| wayside::Manifest {
        format: format.to_string(),
        session: "alpha".to_string(),
        sequence: 1,
        created_at: "2026-11-02T10:00:00+00:00".to_string(),
        env: BTreeMap::new(),
        memory: wayside::MemoryEntry {
            sha256: EMPTY_SHA256.to_string(),
            size: 0,
        },
        files: Vec::new(),
        databases: vec![wayside::DatabaseEntry {
            path: "data/app.db".to_string(),
            bundle_sha256: EMPTY_SHA256.to_string(),
            members: vec![wayside::DatabaseMember {
                path: "data/app.db".to_string(),
                sha256: EMPTY_SHA256.to_string(),
                size: 0,
                executable: false,
            }],
        }],
        directories: Vec::new(),
        lease_epoch: None,
        note: None,
        forked_from: None,
    };
    let rendered = wayside::render_manifest(&build("wayside-checkpoint/1"));
    assert_eq!(
        rendered,
        wayside::render_manifest(&build("wayside-checkpoint/2"))
    );
    assert!(
        rendered.contains("\"format\": \"wayside-checkpoint/2\""),
        "{rendered}"
    );
    assert!(rendered.contains("\"databases\""), "{rendered}");
    // And the rendered bytes are ones the reader accepts, as
    // the same value at /2: staged as the manifest of a real
    // checkpoint directory, they read back through show.
    let base = temp_dir("render-f1-with-database");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("notes.txt", b"plain bytes")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    std::fs::write(manifest_path(&store, "alpha", 1), format!("{rendered}\n")).unwrap();
    let shown = show(&store, "alpha", 1).unwrap();
    assert_eq!(shown, build("wayside-checkpoint/2"));
}

#[test]
fn hand_built_format_1_manifest_with_directories_renders_the_field_at_format_2() {
    // WS-A14, the directories field: a hand built /1 value
    // recording empty directories renders as the /2 rendering
    // of the same value, the directories field standing and
    // no databases field beside it.
    let build = |format: &str| wayside::Manifest {
        format: format.to_string(),
        session: "alpha".to_string(),
        sequence: 1,
        created_at: "2026-11-02T10:00:00+00:00".to_string(),
        env: BTreeMap::new(),
        memory: wayside::MemoryEntry {
            sha256: EMPTY_SHA256.to_string(),
            size: 0,
        },
        files: Vec::new(),
        databases: Vec::new(),
        directories: vec!["spool".to_string()],
        lease_epoch: None,
        note: None,
        forked_from: None,
    };
    let rendered = wayside::render_manifest(&build("wayside-checkpoint/1"));
    assert_eq!(
        rendered,
        wayside::render_manifest(&build("wayside-checkpoint/2"))
    );
    assert!(
        rendered.contains("\"format\": \"wayside-checkpoint/2\""),
        "{rendered}"
    );
    assert!(rendered.contains("\"directories\""), "{rendered}");
    assert!(!rendered.contains("\"databases\""), "{rendered}");
    let base = temp_dir("render-f1-with-directories");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("notes.txt", b"plain bytes")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    std::fs::write(manifest_path(&store, "alpha", 1), format!("{rendered}\n")).unwrap();
    let shown = show(&store, "alpha", 1).unwrap();
    assert_eq!(shown, build("wayside-checkpoint/2"));
}

#[test]
fn hand_built_manifest_with_an_unknown_format_renders_by_its_content() {
    // WS-A14: a format string no reader accepts renders by
    // the value's content rather than verbatim, so the bytes
    // rendered are bytes the reader accepts, stating the
    // content the value carries.
    let build = |format: &str| wayside::Manifest {
        format: format.to_string(),
        session: "alpha".to_string(),
        sequence: 1,
        created_at: "2026-11-02T10:00:00+00:00".to_string(),
        env: BTreeMap::new(),
        memory: wayside::MemoryEntry {
            sha256: EMPTY_SHA256.to_string(),
            size: 0,
        },
        files: Vec::new(),
        databases: Vec::new(),
        directories: vec!["spool".to_string()],
        lease_epoch: None,
        note: None,
        forked_from: None,
    };
    let rendered = wayside::render_manifest(&build("wayside-checkpoint/9"));
    assert_eq!(
        rendered,
        wayside::render_manifest(&build("wayside-checkpoint/2"))
    );
    assert!(
        rendered.contains("\"format\": \"wayside-checkpoint/2\""),
        "{rendered}"
    );
}

/// A /2 store over a two member bundle, the starting point of
/// the damage battery.
fn damaged_v2_store(tag: &str) -> (PathBuf, PathBuf) {
    let base = temp_dir(tag);
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[
            ("notes.txt", b"damage notes"),
            ("data/app.db", b"damage main"),
            ("data/app.db-wal", b"damage wal"),
            ("data/app.db-journal", b"damage journal"),
        ],
    );
    db_checkpoint(&store, "alpha", &state, &["data/app.db"]).unwrap();
    (base, store)
}

fn expect_corrupt_show(store: &Path) -> Error {
    let error = expect_error(show(store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    error
}

#[test]
fn v2_manifest_with_a_repeated_key_is_refused() {
    let (_base, store) = damaged_v2_store("damage-repeat");
    damage_manifest_text(&store, "alpha", 1, &|text| {
        text.replacen(
            "\"sha256\":",
            "\"path\": \"data/app.db\",\n          \"sha256\":",
            1,
        )
    });
    let error = expect_corrupt_show(&store);
    assert!(
        error.message().contains("it repeats the key path"),
        "{}",
        error.message()
    );
}

#[test]
fn v2_manifest_with_an_extra_database_field_is_refused() {
    let (_base, store) = damaged_v2_store("damage-extra-field");
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["databases"][0]["extra"] = serde_json::json!(1);
    });
    expect_corrupt_show(&store);
}

#[test]
fn v2_manifest_missing_a_database_field_is_refused() {
    let (_base, store) = damaged_v2_store("damage-missing-field");
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["databases"][0]
            .as_object_mut()
            .unwrap()
            .remove("bundle_sha256");
    });
    expect_corrupt_show(&store);
}

#[test]
fn v2_manifest_with_members_of_the_wrong_type_is_refused() {
    let (_base, store) = damaged_v2_store("damage-members-type");
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["databases"][0]["members"] = serde_json::json!({});
    });
    expect_corrupt_show(&store);
}

#[test]
fn v2_manifest_with_an_empty_databases_array_is_refused() {
    let (_base, store) = damaged_v2_store("damage-empty-databases");
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["databases"] = serde_json::json!([]);
    });
    expect_corrupt_show(&store);
}

#[test]
fn v2_manifest_with_member_paths_out_of_bundle_order_is_refused() {
    let (_base, store) = damaged_v2_store("damage-member-order");
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["databases"][0]["members"]
            .as_array_mut()
            .unwrap()
            .swap(1, 2);
    });
    let error = expect_corrupt_show(&store);
    assert!(
        error.message().contains("appendages in that order"),
        "{}",
        error.message()
    );
}

#[test]
fn v2_manifest_with_a_member_that_is_not_an_appendage_is_refused() {
    let (_base, store) = damaged_v2_store("damage-member-appendage");
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["databases"][0]["members"][1]["path"] = serde_json::json!("data/other.db");
    });
    expect_corrupt_show(&store);
}

// WS-P41. The recorded path judgement on the database entry's own
// path stood unpinned. The members can stand in correct slot order
// while failing the recorded path rules only when the entry path
// itself fails them, the bundle slots being built from the
// recorded path, so this pin renames the entry path and its
// members together to a parent reference path and its appendages.

#[test]
fn v2_manifest_with_a_database_path_below_a_parent_reference_is_refused() {
    let (_base, store) = damaged_v2_store("damage-database-parent");
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["databases"][0]["path"] = serde_json::json!("../app.db");
        value["databases"][0]["members"][0]["path"] = serde_json::json!("../app.db");
        value["databases"][0]["members"][1]["path"] = serde_json::json!("../app.db-wal");
        value["databases"][0]["members"][2]["path"] = serde_json::json!("../app.db-journal");
    });
    expect_corrupt_show(&store);
}

#[test]
fn v2_manifest_with_a_path_in_files_and_databases_is_refused() {
    let (_base, store) = damaged_v2_store("damage-overlap");
    let member_sha = sha256_hex(b"damage main");
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["files"] = serde_json::json!([
            {
                "path": "data/app.db",
                "sha256": member_sha,
                "size": 11
            },
            {
                "path": "notes.txt",
                "sha256": sha256_hex(b"damage notes"),
                "size": 12
            }
        ]);
    });
    let error = expect_corrupt_show(&store);
    assert!(
        error.message().contains("stands both in the files list"),
        "{}",
        error.message()
    );
}

#[test]
fn v2_manifest_with_two_databases_sharing_a_member_path_is_refused() {
    let (_base, store) = damaged_v2_store("damage-shared-member");
    let wal_sha = sha256_hex(b"damage wal");
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["databases"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "path": "data/app.db-wal",
                "bundle_sha256": wal_sha,
                "members": [
                    {"path": "data/app.db-wal", "sha256": wal_sha, "size": 10}
                ]
            }));
    });
    expect_corrupt_show(&store);
}

#[test]
fn v2_manifest_named_format_1_with_databases_is_refused() {
    let (_base, store) = damaged_v2_store("damage-named-1");
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["format"] = serde_json::json!("wayside-checkpoint/1");
    });
    expect_corrupt_show(&store);
}

#[test]
fn v2_manifest_missing_the_databases_field_is_refused() {
    let (_base, store) = damaged_v2_store("damage-no-databases");
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value.as_object_mut().unwrap().remove("databases");
    });
    expect_corrupt_show(&store);
}

#[test]
fn v2_manifest_with_databases_of_the_wrong_type_is_refused() {
    let (_base, store) = damaged_v2_store("damage-databases-type");
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["databases"] = serde_json::json!({});
    });
    let error = expect_corrupt_show(&store);
    assert!(
        error
            .message()
            .contains("the databases entry is not a list"),
        "{}",
        error.message()
    );
}

#[test]
fn v2_manifest_with_an_empty_members_list_is_refused() {
    let (_base, store) = damaged_v2_store("damage-no-members");
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["databases"][0]["members"] = serde_json::json!([]);
    });
    let error = expect_corrupt_show(&store);
    assert!(
        error
            .message()
            .contains("the database at data/app.db carries no members"),
        "{}",
        error.message()
    );
}

#[test]
fn v2_manifest_with_an_extra_member_field_is_refused() {
    let (_base, store) = damaged_v2_store("damage-member-extra-field");
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["databases"][0]["members"][0]["extra"] = serde_json::json!(1);
    });
    let error = expect_corrupt_show(&store);
    assert!(
        error
            .message()
            .contains("a database member entry does not carry exactly path and sha256 and size"),
        "{}",
        error.message()
    );
}

// WS-16, restore and fork of database payloads.

#[test]
fn restore_places_every_bundle_byte() {
    let base = temp_dir("restore-bundle");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[
            ("notes.txt", b"restore notes"),
            ("data/app.db", b"restore main"),
            ("data/app.db-wal", b"restore wal"),
            ("data/app.db-journal", b"restore journal"),
        ],
    );
    db_checkpoint(&store, "alpha", &state, &["data/app.db"]).unwrap();
    let target = base.join("target");
    restore(&store, "alpha", 1, &target).unwrap();
    let placed = tree_bytes(&target);
    assert_eq!(placed["data/app.db"], b"restore main".to_vec());
    assert_eq!(placed["data/app.db-wal"], b"restore wal".to_vec());
    assert_eq!(placed["data/app.db-journal"], b"restore journal".to_vec());
    assert_eq!(placed["notes.txt"], b"restore notes".to_vec());
    assert!(placed.contains_key("wayside.env"));
    assert!(placed.contains_key("wayside.memory"));
}

#[test]
fn restore_refuses_a_damaged_member_before_placing_a_byte() {
    let base = temp_dir("restore-damaged");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[
            ("data/app.db", b"guarded main"),
            ("data/app.db-wal", b"guarded wal"),
        ],
    );
    db_checkpoint(&store, "alpha", &state, &["data/app.db"]).unwrap();
    flip_first_byte(
        &checkpoint_dir(&store, "alpha", 1)
            .join("files")
            .join("data/app.db-wal"),
    );
    let target = base.join("target");
    let error = expect_error(restore(&store, "alpha", 1, &target));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error.message().contains("data/app.db-wal"),
        "{}",
        error.message()
    );
    assert!(!target.exists(), "restore placed bytes into {target:?}");
}

#[test]
fn rewind_of_a_v2_checkpoint_places_the_bundle() {
    let base = temp_dir("rewind-bundle");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("app.db", b"first main"), ("app.db-wal", b"first wal")],
    );
    db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    std::fs::write(state.join("app.db"), b"second main").unwrap();
    db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    let target = base.join("target");
    rewind(&store, "alpha", 1, &target).unwrap();
    assert_eq!(std::fs::read(target.join("app.db")).unwrap(), b"first main");
    assert_eq!(
        std::fs::read(target.join("app.db-wal")).unwrap(),
        b"first wal"
    );
}

#[test]
fn fork_of_a_v2_checkpoint_keeps_format_and_digests() {
    let base = temp_dir("fork-v2");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[
            ("data/app.db", b"fork main"),
            ("data/app.db-wal", b"fork wal"),
        ],
    );
    let source = db_checkpoint(&store, "alpha", &state, &["data/app.db"]).unwrap();
    let forked = fork(&store, "alpha", 1, "beta").unwrap();
    assert_eq!(forked.format, "wayside-checkpoint/2");
    assert_eq!(forked.databases, source.databases);
    assert_eq!(
        forked.databases[0].bundle_sha256,
        source.databases[0].bundle_sha256
    );
    let alpha_target = base.join("alpha-target");
    let beta_target = base.join("beta-target");
    restore(&store, "alpha", 1, &alpha_target).unwrap();
    restore(&store, "beta", 1, &beta_target).unwrap();
    assert_eq!(tree_bytes(&alpha_target), tree_bytes(&beta_target));
    verify_checkpoint(&store, "beta", 1).unwrap();
}

#[test]
fn fork_of_a_v1_checkpoint_stays_format_1() {
    let base = temp_dir("fork-v1");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("app.db", b"plain main")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let forked = fork(&store, "alpha", 1, "beta").unwrap();
    assert_eq!(forked.format, "wayside-checkpoint/1");
    assert!(forked.databases.is_empty());
}

// WS-17, verify.

#[test]
fn verify_reports_clean_checkpoints_of_both_formats() {
    let base = temp_dir("verify-clean");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("app.db", b"clean main"), ("app.db-wal", b"clean wal")],
    );
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let first = verify_checkpoint(&store, "alpha", 1).unwrap();
    assert_eq!(first.format, "wayside-checkpoint/1");
    db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    let second = verify_checkpoint(&store, "alpha", 2).unwrap();
    assert_eq!(second.format, "wayside-checkpoint/2");
    assert_eq!(second.sequence, 2);
}

#[test]
fn verify_names_a_damaged_file_payload() {
    let base = temp_dir("verify-file");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("notes.txt", b"verify notes"), ("app.db", b"verify main")],
    );
    db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    flip_first_byte(&checkpoint_dir(&store, "alpha", 1).join("files/notes.txt"));
    let error = expect_error(verify_checkpoint(&store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(error.message().contains("notes.txt"), "{}", error.message());
}

#[test]
fn verify_names_a_damaged_member_payload() {
    let base = temp_dir("verify-member");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("app.db", b"verify main"), ("app.db-wal", b"verify wal")],
    );
    db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    flip_first_byte(
        &checkpoint_dir(&store, "alpha", 1)
            .join("files")
            .join("app.db-wal"),
    );
    let error = expect_error(verify_checkpoint(&store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error.message().contains("app.db-wal"),
        "{}",
        error.message()
    );
}

#[test]
fn verify_leaves_the_store_byte_for_byte_unchanged() {
    let base = temp_dir("verify-untouched");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[
            ("app.db", b"untouched main"),
            ("app.db-wal", b"untouched wal"),
        ],
    );
    db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    let before = hash_tree(&store);
    let before_dirs = tree_dirs(&store);
    verify_checkpoint(&store, "alpha", 1).unwrap();
    assert_eq!(hash_tree(&store), before);
    assert_eq!(tree_dirs(&store), before_dirs);
}

#[test]
fn verify_of_a_missing_checkpoint_is_not_found() {
    let base = temp_dir("verify-missing");
    let store = base.join("store");
    let error = expect_error(verify_checkpoint(&store, "alpha", 1));
    assert!(matches!(error, Error::NotFound(_)), "{error:?}");
}

// WS-17's other half: with more than one payload damaged, the
// refusal names the FIRST in the reading order, the recorded
// files, then the bundle's members, then the memory document.
// A file and a member damaged together draw the file's name.
// The member and memory shape is staged with a memory document
// in place, where the damage battery's own stores carry an
// empty one that no byte flip can damage.
#[test]
fn verify_names_the_first_damaged_payload_in_reading_order() {
    let (_base, store) = damaged_v2_store("verify-first-file");
    flip_first_byte(&checkpoint_dir(&store, "alpha", 1).join("files/data/app.db-wal"));
    flip_first_byte(&checkpoint_dir(&store, "alpha", 1).join("files/notes.txt"));
    let error = expect_error(verify_checkpoint(&store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(error.message().contains("notes.txt"), "{}", error.message());
    assert!(
        !error.message().contains("app.db-wal"),
        "{}",
        error.message()
    );

    let base = temp_dir("verify-first-member");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[
            ("data/app.db", b"damage main"),
            ("data/app.db-wal", b"damage wal"),
        ],
    );
    checkpoint_with_databases(
        &store,
        "alpha",
        &state,
        None,
        b"memory-bytes",
        &declare(&["data/app.db"]),
    )
    .unwrap();
    flip_first_byte(&checkpoint_dir(&store, "alpha", 1).join("memory.bin"));
    flip_first_byte(&checkpoint_dir(&store, "alpha", 1).join("files/data/app.db"));
    let error = expect_error(verify_checkpoint(&store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert!(
        error.message().contains("data/app.db"),
        "{}",
        error.message()
    );
    assert!(
        !error.message().contains("memory document"),
        "{}",
        error.message()
    );
}

// WS-18, compare.

#[test]
fn compare_reports_equal_for_identical_bundles() {
    let base = temp_dir("compare-equal");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("app.db", b"same main"), ("app.db-wal", b"same wal")],
    );
    db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    let comparison = compare_checkpoints(&store, "alpha", 1, 2).unwrap();
    assert_eq!(comparison.session, "alpha");
    assert_eq!(comparison.first, 1);
    assert_eq!(comparison.second, 2);
    assert_eq!(comparison.databases.len(), 1);
    assert_eq!(comparison.databases[0].path, "app.db");
    assert_eq!(comparison.databases[0].standing, DatabaseStanding::Equal);
}

#[test]
fn compare_reports_different_for_a_changed_bundle() {
    let base = temp_dir("compare-different");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("app.db", b"changing main"), ("app.db-wal", b"wal one")],
    );
    db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    std::fs::write(state.join("app.db-wal"), b"wal two").unwrap();
    db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    let comparison = compare_checkpoints(&store, "alpha", 1, 2).unwrap();
    assert_eq!(
        comparison.databases[0].standing,
        DatabaseStanding::Different
    );
}

#[test]
fn compare_between_formats_reports_one_side_only() {
    let base = temp_dir("compare-formats");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("app.db", b"mixed main"), ("app.db-wal", b"mixed wal")],
    );
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    let forward = compare_checkpoints(&store, "alpha", 1, 2).unwrap();
    assert_eq!(forward.databases.len(), 1);
    assert_eq!(forward.databases[0].standing, DatabaseStanding::OnlySecond);
    let backward = compare_checkpoints(&store, "alpha", 2, 1).unwrap();
    assert_eq!(backward.databases[0].standing, DatabaseStanding::OnlyFirst);
}

#[test]
fn compare_of_two_format_1_checkpoints_reports_no_databases() {
    let base = temp_dir("compare-empty");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("app.db", b"plain main")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    let comparison = compare_checkpoints(&store, "alpha", 1, 2).unwrap();
    assert!(comparison.databases.is_empty());
}

#[test]
fn compare_answers_from_the_record_with_damaged_payloads() {
    let base = temp_dir("compare-record");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[
            ("app.db", b"recorded main"),
            ("app.db-wal", b"recorded wal"),
        ],
    );
    db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    flip_first_byte(
        &checkpoint_dir(&store, "alpha", 2)
            .join("files")
            .join("app.db-wal"),
    );
    // Verify now refuses the damaged checkpoint, and compare
    // still answers from the recorded digests alone.
    assert!(matches!(
        expect_error(verify_checkpoint(&store, "alpha", 2)),
        Error::Corrupt(_)
    ));
    let comparison = compare_checkpoints(&store, "alpha", 1, 2).unwrap();
    assert_eq!(comparison.databases[0].standing, DatabaseStanding::Equal);
}

#[test]
fn an_edited_bundle_digest_verifies_clean_and_compares_different() {
    // The bound WS-23 states, pinned: verify never recomputes
    // the recorded bundle digest, so an edited bundle_sha256
    // is taken as the record, while compare answers from the
    // recorded digests alone (WS-A29).
    let base = temp_dir("compare-edited-digest");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("app.db", b"bundle main"), ("app.db-wal", b"bundle wal")],
    );
    db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    let edited = sha256_hex(b"a bundle that stands nowhere on disk");
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["databases"][0]["bundle_sha256"] = serde_json::json!(edited.clone());
    });
    // The edited record reads back as the record, and verify
    // returns it clean, its payload untouched and its digest
    // taken as recorded.
    let shown = show(&store, "alpha", 1).unwrap();
    assert_eq!(shown.databases[0].bundle_sha256, edited);
    let verified = verify_checkpoint(&store, "alpha", 1).unwrap();
    assert_eq!(verified.databases[0].bundle_sha256, edited);
    // Compare judges the pair by the recorded digests, so the
    // two records of one bundle stand Different.
    let comparison = compare_checkpoints(&store, "alpha", 1, 2).unwrap();
    assert_eq!(
        comparison.databases[0].standing,
        DatabaseStanding::Different
    );
}

#[test]
fn verify_strict_catches_an_edited_bundle_digest_while_bare_verify_accepts_it() {
    // WS-25: verify_checkpoint_strict and CLI verify --strict
    // recompute bundle_sha256 from verified member bytes in
    // bundle order and fail with Error::Corrupt when edited,
    // while bare verify_checkpoint and CLI verify preserve
    // WS-23 compatibility.
    let base = temp_dir("verify-strict-bundle");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[
            ("notes.txt", b"plain notes"),
            ("app.db", b"bundle main"),
            ("app.db-wal", b"bundle wal"),
        ],
    );
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();

    // Clean checkpoints of both /1 and /2 pass strict verification.
    assert_eq!(
        verify_checkpoint_strict(&store, "alpha", 1)
            .unwrap()
            .sequence,
        1
    );
    assert_eq!(
        verify_checkpoint_strict(&store, "alpha", 2)
            .unwrap()
            .sequence,
        2
    );
    let cli_clean = run_cli(&store, &["verify", "--strict", "alpha", "2"]);
    assert_eq!(cli_clean.status, 0, "{}", cli_clean.stderr);
    assert_eq!(cli_clean.stdout, "verified session alpha checkpoint 2\n");
    let cli_prefix = run_cli(&store, &["verify", "--s", "alpha", "2"]);
    assert_eq!(cli_prefix.status, 0, "{}", cli_prefix.stderr);
    assert_eq!(cli_prefix.stdout, "verified session alpha checkpoint 2\n");

    // Edit bundle_sha256 without touching member bytes.
    let edited = sha256_hex(b"tampered bundle digest");
    damage_manifest_json(&store, "alpha", 2, &|value| {
        value["databases"][0]["bundle_sha256"] = serde_json::json!(edited.clone());
    });
    let before_files = tree_bytes(&store);

    // Bare verify still succeeds per WS-23.
    assert_eq!(
        verify_checkpoint(&store, "alpha", 2).unwrap().databases[0].bundle_sha256,
        edited
    );
    let bare_cli = run_cli(&store, &["verify", "alpha", "2"]);
    assert_eq!(bare_cli.status, 0, "{}", bare_cli.stderr);

    // Strict verify refuses as Error::Corrupt naming app.db and writes nothing.
    let err = expect_error(verify_checkpoint_strict(&store, "alpha", 2));
    assert!(matches!(err, Error::Corrupt(_)), "{err:?}");
    assert!(
        err.message()
            .contains("the bundle digest for app.db does not match its recorded members"),
        "{}",
        err.message()
    );
    let strict_cli = run_cli(&store, &["verify", "--strict", "alpha", "2"]);
    assert_eq!(strict_cli.status, 2, "{}", strict_cli.stderr);
    assert!(
        strict_cli.stderr.contains("app.db"),
        "{}",
        strict_cli.stderr
    );
    assert_eq!(tree_bytes(&store), before_files);

    // An explicit value on --strict is refused at exit 2 as a boolean flag.
    let bad_flag = run_cli(&store, &["verify", "--strict=yes", "alpha", "2"]);
    assert_eq!(bad_flag.status, 2, "{}", bad_flag.stderr);
    assert!(
        bad_flag
            .stderr
            .contains("argument --strict: ignored explicit argument 'yes'"),
        "{}",
        bad_flag.stderr
    );
}

#[test]
fn case_variant_shm_is_excluded_and_case_variant_wal_or_journal_is_refused() {
    // WS-25: case-insensitive -shm companions (such as app.db-SHM)
    // are excluded from files and bundles alike, while non-lowercase
    // -WAL or -JOURNAL companions beside a declared database are
    // refused cleanly before taking the lock so case-insensitive
    // filesystems never record a live companion in both files and
    // databases.
    let base = temp_dir("ws25-db-case-companions");
    let store = base.join("store");
    let state_shm = make_state(
        &base.join("state-shm"),
        &[
            ("notes.txt", b"notes"),
            ("data/app.db", b"main db bytes"),
            ("data/app.db-SHM", b"uppercase shm bytes"),
        ],
    );
    let manifest = db_checkpoint(&store, "alpha", &state_shm, &["data/app.db"]).unwrap();
    let file_paths: Vec<&str> = manifest
        .files
        .iter()
        .map(|entry| entry.path.as_str())
        .collect();
    assert_eq!(file_paths, ["notes.txt"]);
    let member_paths: Vec<&str> = manifest.databases[0]
        .members
        .iter()
        .map(|member| member.path.as_str())
        .collect();
    assert_eq!(member_paths, ["data/app.db"]);
    let restored = base.join("restored-shm");
    restore(&store, "alpha", 1, &restored).unwrap();
    assert!(!restored.join("data/app.db-SHM").exists());
    assert!(!restored.join("data/app.db-shm").exists());

    for bad_companion in ["data/app.db-WAL", "data/app.db-Journal"] {
        let tag = bad_companion.replace('/', "_");
        let state_bad = make_state(
            &base.join(format!("state-{tag}")),
            &[
                ("data/app.db", b"main db bytes"),
                (bad_companion, b"variant sidecar bytes"),
            ],
        );
        let err = expect_error(db_checkpoint(&store, "alpha", &state_bad, &["data/app.db"]));
        assert!(matches!(err, Error::Wayside(_)), "{bad_companion}: {err:?}");
        assert!(
            err.message()
                .contains("sidecars must use lowercase -wal or -journal"),
            "{bad_companion}: {}",
            err.message()
        );
    }

    // Declaring a case-variant sidecar alongside its main file is also refused.
    let state_decl = make_state(
        &base.join("state-decl"),
        &[("data/app.db", b"main"), ("data/app.db-WAL", b"wal")],
    );
    let decl_err = expect_error(db_checkpoint(
        &store,
        "alpha",
        &state_decl,
        &["data/app.db", "data/app.db-WAL"],
    ));
    assert!(matches!(decl_err, Error::Wayside(_)), "{decl_err:?}");
    assert!(
        decl_err.message().contains("is the sidecar of"),
        "{}",
        decl_err.message()
    );
    assert_eq!(list_checkpoints(&store, "alpha").unwrap().len(), 1);
}

#[test]
fn compare_reports_each_database_path_in_order() {
    let base = temp_dir("compare-paths");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[
            ("a.db", b"a main"),
            ("b.db", b"b main"),
            ("b.db-wal", b"b wal one"),
        ],
    );
    db_checkpoint(&store, "alpha", &state, &["b.db", "a.db"]).unwrap();
    std::fs::write(state.join("b.db-wal"), b"b wal two").unwrap();
    db_checkpoint(&store, "alpha", &state, &["b.db", "a.db"]).unwrap();
    let comparison = compare_checkpoints(&store, "alpha", 1, 2).unwrap();
    let standings: Vec<(&str, &DatabaseStanding)> = comparison
        .databases
        .iter()
        .map(|entry| (entry.path.as_str(), &entry.standing))
        .collect();
    assert_eq!(
        standings,
        [
            ("a.db", &DatabaseStanding::Equal),
            ("b.db", &DatabaseStanding::Different)
        ]
    );
}

// WS-A69: compare's missing checkpoint refusal. Compare
// loads the first manifest and then the second, so a
// missing checkpoint draws load_manifest's NotFound refusal
// naming that checkpoint, and when both are missing the
// refusal names the first. The pins below stage a session
// holding checkpoint 1 alone. The both missing pin answers
// the plausible wrong form of a swap of the two load lines,
// which would name 8 where the standing order names 9, and
// the one side pins hold the refusal's class and text
// against a compare reworked to judge presence before
// loading, which would change the refusal's class or text.

#[test]
fn compare_with_a_missing_second_checkpoint_is_not_found() {
    let base = temp_dir("compare-missing-second");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("app.db", b"main")]);
    db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    let error = expect_error(compare_checkpoints(&store, "alpha", 1, 9));
    assert!(matches!(error, Error::NotFound(_)), "{error:?}");
    assert!(
        error
            .message()
            .contains("session alpha holds no checkpoint 9 in the store at"),
        "{error:?}"
    );
}

#[test]
fn compare_with_a_missing_first_checkpoint_is_not_found() {
    let base = temp_dir("compare-missing-first");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("app.db", b"main")]);
    db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    let error = expect_error(compare_checkpoints(&store, "alpha", 9, 1));
    assert!(matches!(error, Error::NotFound(_)), "{error:?}");
    assert!(
        error
            .message()
            .contains("session alpha holds no checkpoint 9 in the store at"),
        "{error:?}"
    );
}

#[test]
fn compare_with_both_checkpoints_missing_names_the_first() {
    let base = temp_dir("compare-missing-both");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("app.db", b"main")]);
    db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    let error = expect_error(compare_checkpoints(&store, "alpha", 9, 8));
    assert!(matches!(error, Error::NotFound(_)), "{error:?}");
    assert!(
        error
            .message()
            .contains("session alpha holds no checkpoint 9 in the store at"),
        "{error:?}"
    );
}

// The command line surface of the slice.

#[test]
fn cli_database_checkpoint_round_trip() {
    let base = temp_dir("cli-round-trip");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[
            ("data/app.db", b"cli main"),
            ("data/app.db-wal", b"cli wal"),
        ],
    );
    let recorded = run_cli(
        &store,
        &[
            "checkpoint",
            "alpha",
            "--state",
            state.to_str().unwrap(),
            "--database",
            "data/app.db",
        ],
    );
    assert_eq!(recorded.status, 0, "{}", recorded.stderr);
    assert_eq!(recorded.stdout, "session alpha checkpoint 1\n");
    let shown = run_cli(&store, &["show", "alpha", "1"]);
    assert_eq!(shown.status, 0, "{}", shown.stderr);
    assert!(shown.stdout.contains("\"databases\""), "{}", shown.stdout);
    assert!(shown.stdout.contains("data/app.db"), "{}", shown.stdout);
    let target = base.join("target");
    let restored = run_cli(
        &store,
        &[
            "restore",
            "alpha",
            "1",
            "--target",
            target.to_str().unwrap(),
        ],
    );
    assert_eq!(restored.status, 0, "{}", restored.stderr);
    assert_eq!(
        std::fs::read(target.join("data/app.db-wal")).unwrap(),
        b"cli wal"
    );
}

#[test]
fn cli_verify_and_compare_lines() {
    let base = temp_dir("cli-verify-compare");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("app.db", b"cli main"), ("app.db-wal", b"cli wal one")],
    );
    let plain = run_cli(
        &store,
        &["checkpoint", "alpha", "--state", state.to_str().unwrap()],
    );
    assert_eq!(plain.status, 0, "{}", plain.stderr);
    let with_db = run_cli(
        &store,
        &[
            "checkpoint",
            "alpha",
            "--state",
            state.to_str().unwrap(),
            "--database",
            "app.db",
        ],
    );
    assert_eq!(with_db.status, 0, "{}", with_db.stderr);
    let verified = run_cli(&store, &["verify", "alpha", "2"]);
    assert_eq!(verified.status, 0, "{}", verified.stderr);
    assert_eq!(verified.stdout, "verified session alpha checkpoint 2\n");
    let one_side = run_cli(&store, &["compare", "alpha", "1", "2"]);
    assert_eq!(one_side.status, 0, "{}", one_side.stderr);
    assert_eq!(one_side.stdout, "app.db recorded on checkpoint 2 only\n");
    std::fs::write(state.join("app.db-wal"), b"cli wal two").unwrap();
    let third = run_cli(
        &store,
        &[
            "checkpoint",
            "alpha",
            "--state",
            state.to_str().unwrap(),
            "--database",
            "app.db",
        ],
    );
    assert_eq!(third.status, 0, "{}", third.stderr);
    let different = run_cli(&store, &["compare", "alpha", "2", "3"]);
    assert_eq!(different.stdout, "app.db different\n");
    // WS-A61: the one sided line naming the first checkpoint,
    // the one compare line shape no other assertion in this
    // pin produces, so an interpolation swapped to the second
    // checkpoint's number fails here.
    let first_only = run_cli(&store, &["compare", "alpha", "3", "1"]);
    assert_eq!(first_only.status, 0, "{}", first_only.stderr);
    assert_eq!(first_only.stdout, "app.db recorded on checkpoint 3 only\n");
    let fourth = run_cli(
        &store,
        &[
            "checkpoint",
            "alpha",
            "--state",
            state.to_str().unwrap(),
            "--database",
            "app.db",
        ],
    );
    assert_eq!(fourth.status, 0, "{}", fourth.stderr);
    let equal = run_cli(&store, &["compare", "alpha", "3", "4"]);
    assert_eq!(equal.stdout, "app.db equal\n");
    let empty = run_cli(&store, &["compare", "alpha", "1", "1"]);
    assert_eq!(empty.status, 0, "{}", empty.stderr);
    assert_eq!(empty.stdout, "");
}

// WS-A69: the command line compare against a missing
// checkpoint draws the library's NotFound refusal at exit
// 2, naming the missing sequence.

#[test]
fn cli_compare_against_a_missing_checkpoint_is_refused() {
    let base = temp_dir("cli-compare-missing");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("app.db", b"cli main")]);
    let recorded = run_cli(
        &store,
        &["checkpoint", "alpha", "--state", state.to_str().unwrap()],
    );
    assert_eq!(recorded.status, 0, "{}", recorded.stderr);
    let missing = run_cli(&store, &["compare", "alpha", "1", "9"]);
    assert_eq!(missing.status, 2, "{}", missing.stderr);
    assert!(
        missing
            .stderr
            .contains("session alpha holds no checkpoint 9 in the store at"),
        "{}",
        missing.stderr
    );
}

#[test]
fn cli_verify_of_a_damaged_store_exits_two_without_a_traceback() {
    let base = temp_dir("cli-verify-damaged");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("app.db", b"cli main"), ("app.db-wal", b"cli wal")],
    );
    db_checkpoint(&store, "alpha", &state, &["app.db"]).unwrap();
    flip_first_byte(
        &checkpoint_dir(&store, "alpha", 1)
            .join("files")
            .join("app.db-wal"),
    );
    let verified = run_cli(&store, &["verify", "alpha", "1"]);
    assert_eq!(verified.status, 2);
    assert!(
        verified.stderr.starts_with("error: "),
        "{}",
        verified.stderr
    );
    assert!(
        verified.stderr.contains("app.db-wal"),
        "{}",
        verified.stderr
    );
    assert!(
        !verified.stderr.contains("Traceback"),
        "{}",
        verified.stderr
    );
}

#[test]
fn cli_database_option_accepts_an_unambiguous_prefix() {
    let base = temp_dir("cli-prefix");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("app.db", b"prefix main")]);
    let recorded = run_cli(
        &store,
        &[
            "checkpoint",
            "alpha",
            "--state",
            state.to_str().unwrap(),
            "--data",
            "app.db",
        ],
    );
    assert_eq!(recorded.status, 0, "{}", recorded.stderr);
    let manifest = show(&store, "alpha", 1).unwrap();
    assert_eq!(manifest.format, "wayside-checkpoint/2");
}

// The frozen /2 store, written by this slice's own command
// line. The production record stands in MANIFEST.md beside
// the fixture.

#[test]
fn fixture_database_snapshot() {
    let fixture = fixture_root("database-snapshot");
    let base = temp_dir("fixture-database-snapshot");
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
        assert_eq!(bytes.len(), size, "inventory size for {rel}");
        assert_eq!(sha256_hex(&bytes), hash, "inventory hash for {rel}");
    }

    let listed = run_cli(&store, &["list", "alpha"]);
    assert_eq!(listed.status, 0, "{}", listed.stderr);
    let expected_list = std::fs::read_to_string(fixture.join("expected-list-alpha.txt")).unwrap();
    assert_eq!(listed.stdout, expected_list);

    for sequence in [1, 2, 3] {
        let shown = run_cli(&store, &["show", "alpha", &sequence.to_string()]);
        assert_eq!(shown.status, 0, "{}", shown.stderr);
        let expected_show =
            std::fs::read_to_string(fixture.join(format!("expected-show-alpha-{sequence}.txt")))
                .unwrap();
        assert_eq!(shown.stdout, expected_show, "show for {sequence}");
        let verified = run_cli(&store, &["verify", "alpha", &sequence.to_string()]);
        assert_eq!(verified.status, 0, "{}", verified.stderr);
        let expected_verify =
            std::fs::read_to_string(fixture.join(format!("expected-verify-alpha-{sequence}.txt")))
                .unwrap();
        assert_eq!(verified.stdout, expected_verify, "verify for {sequence}");
    }

    for (first, second) in [(1, 2), (2, 3), (1, 1)] {
        let compared = run_cli(
            &store,
            &["compare", "alpha", &first.to_string(), &second.to_string()],
        );
        assert_eq!(compared.status, 0, "{}", compared.stderr);
        let expected_compare =
            std::fs::read_to_string(fixture.join(format!("expected-compare-{first}-{second}.txt")))
                .unwrap();
        assert_eq!(
            compared.stdout, expected_compare,
            "compare for {first} and {second}"
        );
    }

    let target = base.join("restore-alpha-2");
    let restored = run_cli(
        &store,
        &[
            "restore",
            "alpha",
            "2",
            "--target",
            target.to_str().unwrap(),
        ],
    );
    assert_eq!(restored.status, 0, "{}", restored.stderr);
    let expected_tree = tree_bytes(&fixture.join("expected-restore").join("alpha-2"));
    assert_eq!(tree_bytes(&target), expected_tree);

    // A checkpoint this code writes into a copy of the frozen
    // store takes the next sequence and reads back.
    let state = make_state(
        &base.join("fresh-state"),
        &[
            ("data/app.db", b"fixture main, fourth writing"),
            ("data/app.db-wal", b"fixture wal, fourth writing"),
        ],
    );
    let manifest = db_checkpoint(&store, "alpha", &state, &["data/app.db"]).unwrap();
    assert_eq!(manifest.sequence, 4);
    assert_eq!(manifest.format, "wayside-checkpoint/2");
    assert_eq!(show(&store, "alpha", 4).unwrap(), manifest);
}

// WS-S2, WS-27: a flagged restore places a declared bundle
// into a populated target, and a damaged member leaves the
// populated target byte for byte as it was found.

#[test]
fn flagged_restore_places_a_bundle_member_in_a_populated_target() {
    let base = temp_dir("overwrite-bundle");
    let store = base.join("store");
    let main_bytes: &[u8] = b"synthetic database main bytes";
    let wal_bytes: &[u8] = b"synthetic wal bytes";
    let state = make_state(
        &base.join("state"),
        &[("data/app.db", main_bytes), ("data/app.db-wal", wal_bytes)],
    );
    db_checkpoint(&store, "alpha", &state, &["data/app.db"]).unwrap();
    let target = make_state(
        &base.join("target"),
        &[("data/app.db", b"STALE"), ("extra.txt", b"extra")],
    );
    let options = wayside::RestoreOptions {
        overwrite: true,
        ..wayside::RestoreOptions::default()
    };
    wayside::restore_with_options(&store, "alpha", 1, &target, &options).unwrap();
    assert_eq!(
        std::fs::read(target.join("data/app.db")).unwrap(),
        main_bytes
    );
    assert_eq!(
        std::fs::read(target.join("data/app.db-wal")).unwrap(),
        wal_bytes
    );
    assert!(!target.join("extra.txt").exists());
}

#[test]
fn flagged_restore_leaves_a_populated_target_untouched_by_a_damaged_member() {
    let base = temp_dir("overwrite-bundle-damaged");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("data/app.db", b"synthetic database main bytes")],
    );
    db_checkpoint(&store, "alpha", &state, &["data/app.db"]).unwrap();
    flip_first_byte(&checkpoint_dir(&store, "alpha", 1).join("files/data/app.db"));
    let target = make_state(
        &base.join("target"),
        &[("mine.txt", b"mine"), ("data/app.db", b"standing copy")],
    );
    let before = tree_bytes(&target);
    let options = wayside::RestoreOptions {
        overwrite: true,
        ..wayside::RestoreOptions::default()
    };
    let error = expect_error(wayside::restore_with_options(
        &store, "alpha", 1, &target, &options,
    ));
    assert!(matches!(error, Error::Corrupt(_)), "{error:?}");
    assert_eq!(tree_bytes(&target), before);
}
