//! The wayside-checkpoint/3 pins of WS-S3: the blob store
//! and its layout (WS-29), streaming capture and the bundle
//! bracket (WS-30), Copy-on-Write materialization and
//! normalization (WS-31), the executable bit (WS-32), ignore
//! filtering (WS-33), the note and the lease epoch (WS-34),
//! and verify and the path based reader (WS-35). On this
//! machine the FICLONE clone is intercepted with EPERM, as
//! the contract's probe preamble records, so every
//! materialization pin here runs through the streaming
//! fallback and judges the placed bytes and modes, which are
//! the same on either path.

use std::fs;
use std::path::{Path, PathBuf};

use wayside::{
    checkpoint, checkpoint_with_databases_and_reader, checkpoint_with_options, fork,
    list_checkpoints, render_manifest, restore, restore_with_options, rewind, show,
    verify_checkpoint, verify_checkpoint_strict, CheckpointOptions, Error, IngestSources,
    RestoreOptions, StateTreeReader,
};
mod common;

use common::{
    checkpoint_dir, copy_tree, damage_manifest_json, declare, expect_error, fixture_root,
    make_state, manifest_path, run_cli, sha256_hex, tree_bytes,
};

fn temp_dir(tag: &str) -> PathBuf {
    common::temp_dir("wayside-blobstore", tag)
}

fn v3_options() -> CheckpointOptions {
    CheckpointOptions {
        v3: true,
        ..CheckpointOptions::default()
    }
}

fn blob_path(store: &Path, sha256: &str) -> PathBuf {
    store.join("blobs").join(&sha256[..2]).join(&sha256[2..])
}

fn blob_count(store: &Path) -> usize {
    fn walk(dir: &Path, count: &mut usize) {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, count);
                } else {
                    *count += 1;
                }
            }
        }
    }
    let mut count = 0;
    walk(&store.join("blobs"), &mut count);
    count
}

#[cfg(unix)]
fn mode_of(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).unwrap().permissions().mode() & 0o777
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
        v3_options(),
    )
    .unwrap()
}

// WS-29: a v3 request writes wayside-checkpoint/3, the
// checkpoint directory carries the manifest alone, and
// every payload stands in the blob store at the fan-out
// address its recorded hash names, finished read-only.
#[test]
fn v3_request_writes_the_blob_layout() {
    let base = temp_dir("v3-layout");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("a.txt", b"alpha bytes"), ("sub/b.txt", b"nested bytes")],
    );
    let manifest = checkpoint_v3(&store, "alpha", &state, b"memory bytes");
    assert_eq!(manifest.format, "wayside-checkpoint/3");
    let dir = checkpoint_dir(&store, "alpha", 1);
    let names: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["manifest.json".to_string()]);
    for entry in &manifest.files {
        let blob = blob_path(&store, &entry.sha256);
        assert!(blob.is_file(), "{}", blob.display());
        assert_eq!(fs::read(&blob).unwrap().len() as i128, entry.size);
    }
    let memory_blob = blob_path(&store, &manifest.memory.sha256);
    assert_eq!(fs::read(&memory_blob).unwrap(), b"memory bytes");
    #[cfg(unix)]
    {
        let blob = blob_path(&store, &manifest.files[0].sha256);
        assert_eq!(mode_of(&blob), 0o444);
    }
}

// WS-29: on an uninitialized store with no v3 request the
// standing writer writes /1 exactly as it wrote it, and no
// blobs directory stands.
#[test]
fn default_options_on_an_uninitialized_store_write_v1() {
    let base = temp_dir("default-v1");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"alpha")]);
    let manifest = checkpoint_with_options(
        &store,
        "alpha",
        &state,
        None,
        Some(b""),
        &[],
        IngestSources::default(),
        CheckpointOptions::default(),
    )
    .unwrap();
    assert_eq!(manifest.format, "wayside-checkpoint/1");
    assert!(!store.join("blobs").exists());
    assert!(checkpoint_dir(&store, "alpha", 1).join("files").is_dir());
    assert!(checkpoint_dir(&store, "alpha", 1)
        .join("memory.bin")
        .is_file());
}

// WS-29 and WS-33: ignore paths alone are not a v3 request,
// so a capture naming only ignores on an uninitialized
// store still writes /1.
#[test]
fn ignore_options_alone_do_not_request_v3() {
    let base = temp_dir("ignore-not-v3");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("a.txt", b"alpha"), ("skip/c.txt", b"skipped")],
    );
    let options = CheckpointOptions {
        ignore: declare(&["skip"]),
        ..CheckpointOptions::default()
    };
    let manifest = checkpoint_with_options(
        &store,
        "alpha",
        &state,
        None,
        Some(b""),
        &[],
        IngestSources::default(),
        options,
    )
    .unwrap();
    assert_eq!(manifest.format, "wayside-checkpoint/1");
    assert_eq!(manifest.files.len(), 1);
    assert!(!store.join("blobs").exists());
}

// WS-29: once a store stands initialized, every writer
// writes /3, including a plain checkpoint naming no option
// for another session.
#[test]
fn initialized_store_writes_v3_without_a_request() {
    let base = temp_dir("initialized");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"alpha")]);
    checkpoint_v3(&store, "alpha", &state, b"");
    let manifest = checkpoint(&store, "beta", &state, None, b"").unwrap();
    assert_eq!(manifest.format, "wayside-checkpoint/3");
    assert!(blob_path(&store, &manifest.files[0].sha256).is_file());
}

// WS-34: the note and the lease epoch stand in the /3
// manifest exactly when named, rendered in the sorted
// order with lease_epoch after format and note after
// memory, and a /3 checkpoint named without them carries
// neither, in the value or in the rendering.
#[test]
fn note_and_lease_epoch_stand_exactly_when_given() {
    let base = temp_dir("note-epoch");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"alpha")]);
    let options = CheckpointOptions {
        v3: true,
        note: Some("held for the night run".to_string()),
        lease_epoch: Some(42),
        ..CheckpointOptions::default()
    };
    let manifest = checkpoint_with_options(
        &store,
        "alpha",
        &state,
        None,
        Some(b""),
        &[],
        IngestSources::default(),
        options,
    )
    .unwrap();
    assert_eq!(manifest.note.as_deref(), Some("held for the night run"));
    assert_eq!(manifest.lease_epoch, Some(42));
    let rendered = render_manifest(&manifest);
    let format_at = rendered.find("\"format\"").unwrap();
    let epoch_at = rendered.find("\"lease_epoch\": 42").unwrap();
    let memory_at = rendered.find("\"memory\"").unwrap();
    let note_at = rendered
        .find("\"note\": \"held for the night run\"")
        .unwrap();
    assert!(format_at < epoch_at && epoch_at < memory_at && memory_at < note_at);
    let shown = show(&store, "alpha", 1).unwrap();
    assert_eq!(shown, manifest);
    let plain = checkpoint_v3(&store, "beta", &state, b"");
    assert_eq!(plain.note, None);
    assert_eq!(plain.lease_epoch, None);
    let rendered = render_manifest(&plain);
    assert!(!rendered.contains("\"note\""), "{rendered}");
    assert!(!rendered.contains("\"lease_epoch\""), "{rendered}");
}

// WS-34: naming a note alone is a v3 request for the call.
#[test]
fn a_note_alone_requests_v3() {
    let base = temp_dir("note-requests");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"alpha")]);
    let options = CheckpointOptions {
        note: Some("just a note".to_string()),
        ..CheckpointOptions::default()
    };
    let manifest = checkpoint_with_options(
        &store,
        "alpha",
        &state,
        None,
        Some(b""),
        &[],
        IngestSources::default(),
        options,
    )
    .unwrap();
    assert_eq!(manifest.format, "wayside-checkpoint/3");
}

// WS-34: a note past 512 characters refuses the checkpoint
// naming the bound, before any byte is copied, so no blob
// stands and no session is created.
#[test]
fn note_past_the_bound_refuses_naming_the_bound() {
    let base = temp_dir("note-bound");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"alpha")]);
    let options = CheckpointOptions {
        v3: true,
        note: Some("x".repeat(513)),
        ..CheckpointOptions::default()
    };
    let error = expect_error(checkpoint_with_options(
        &store,
        "alpha",
        &state,
        None,
        Some(b""),
        &[],
        IngestSources::default(),
        options,
    ));
    assert!(matches!(error, Error::Wayside(_)), "{error}");
    assert!(error.message().contains("512"), "{error}");
    assert!(!store.join("blobs").exists());
}

// WS-29 and WS-34: a /1 document carrying a note refuses as
// corrupt under the field set discipline when it is read.
#[test]
fn v1_document_carrying_a_note_refuses_as_corrupt() {
    let base = temp_dir("v1-note");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"alpha")]);
    checkpoint(&store, "alpha", &state, None, b"").unwrap();
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value
            .as_object_mut()
            .unwrap()
            .insert("note".to_string(), serde_json::json!("smuggled"));
    });
    let error = expect_error(show(&store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error}");
    assert!(
        error
            .message()
            .contains("the field set is not the recorded one"),
        "{error}"
    );
}

// WS-32: a /2 database member entry carrying the executable
// field refuses as corrupt, the field being /3 only.
#[test]
fn v2_member_carrying_the_executable_field_refuses_as_corrupt() {
    let base = temp_dir("v2-executable");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("data/app.db", b"db bytes")]);
    let manifest = checkpoint_with_options(
        &store,
        "alpha",
        &state,
        None,
        Some(b""),
        &declare(&["data/app.db"]),
        IngestSources::default(),
        CheckpointOptions::default(),
    )
    .unwrap();
    assert_eq!(manifest.format, "wayside-checkpoint/2");
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["databases"][0]["members"][0]
            .as_object_mut()
            .unwrap()
            .insert("executable".to_string(), serde_json::json!(true));
    });
    let error = expect_error(show(&store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error}");
}

// WS-29: a /3 document carrying a field its format does not
// name refuses as corrupt.
#[test]
fn v3_document_with_an_unknown_field_refuses_as_corrupt() {
    let base = temp_dir("v3-unknown-field");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"alpha")]);
    checkpoint_v3(&store, "alpha", &state, b"");
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value
            .as_object_mut()
            .unwrap()
            .insert("bogus".to_string(), serde_json::json!(1));
    });
    let error = expect_error(show(&store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error}");
    assert!(
        error
            .message()
            .contains("the field set is not the recorded one"),
        "{error}"
    );
}

// WS-32: the executable field standing with a value other
// than true in a /3 document refuses as corrupt.
#[test]
fn v3_entry_with_executable_false_refuses_as_corrupt() {
    let base = temp_dir("v3-executable-false");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"alpha")]);
    checkpoint_v3(&store, "alpha", &state, b"");
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["files"][0]
            .as_object_mut()
            .unwrap()
            .insert("executable".to_string(), serde_json::json!(false));
    });
    let error = expect_error(show(&store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error}");
    assert!(error.message().contains("is not the value true"), "{error}");
}

// WS-29: deduplication is store-wide, so two checkpoints of
// one tree and a checkpoint of the same tree in another
// session hold one blob per distinct payload between them.
#[test]
fn checkpoints_and_sessions_share_blobs() {
    let base = temp_dir("dedup");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("a.txt", b"alpha"), ("b.txt", b"beta")],
    );
    checkpoint_v3(&store, "alpha", &state, b"memory");
    // Two files and the memory document: three payloads.
    assert_eq!(blob_count(&store), 3);
    checkpoint_v3(&store, "alpha", &state, b"memory");
    assert_eq!(blob_count(&store), 3);
    checkpoint_v3(&store, "beta", &state, b"memory");
    assert_eq!(blob_count(&store), 3);
}

// WS-29: a blob standing at its address is never rewritten,
// so a later checkpoint of the same bytes leaves the blob's
// inode and modification time untouched.
#[cfg(unix)]
#[test]
fn a_standing_blob_is_never_rewritten() {
    use std::os::unix::fs::MetadataExt;
    let base = temp_dir("blob-standing");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"alpha")]);
    let manifest = checkpoint_v3(&store, "alpha", &state, b"");
    let blob = blob_path(&store, &manifest.files[0].sha256);
    let before = fs::metadata(&blob).unwrap();
    checkpoint_v3(&store, "beta", &state, b"");
    let after = fs::metadata(&blob).unwrap();
    assert_eq!(before.ino(), after.ino());
    assert_eq!(before.mtime(), after.mtime());
    assert_eq!(before.mtime_nsec(), after.mtime_nsec());
}

// WS-35 and WS-36: a damaged blob fails every checkpoint
// referencing it, at verify and at restore alike, in the
// standing corrupt family naming the payload.
#[test]
fn damaged_blob_fails_every_referencing_checkpoint() {
    let base = temp_dir("damaged-blob");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"alpha bytes")]);
    let manifest = checkpoint_v3(&store, "alpha", &state, b"");
    checkpoint_v3(&store, "beta", &state, b"");
    let blob = blob_path(&store, &manifest.files[0].sha256);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&blob, fs::Permissions::from_mode(0o644)).unwrap();
    }
    let mut bytes = fs::read(&blob).unwrap();
    bytes[0] ^= 0xff;
    fs::write(&blob, &bytes).unwrap();
    for session in ["alpha", "beta"] {
        let error = expect_error(verify_checkpoint(&store, session, 1));
        assert!(matches!(error, Error::Corrupt(_)), "{error}");
        assert!(
            error
                .message()
                .contains("the payload for a.txt does not match its recorded hash and size"),
            "{error}"
        );
        let target = base.join(format!("out-{session}"));
        let error = expect_error(restore(&store, session, 1, &target));
        assert!(matches!(error, Error::Corrupt(_)), "{error}");
        assert!(!target.exists());
    }
}

// WS-35: a missing blob refuses in the same family as a
// missing payload refuses on the standing formats.
#[test]
fn missing_blob_refuses_in_the_missing_payload_family() {
    let base = temp_dir("missing-blob");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"alpha")]);
    let manifest = checkpoint_v3(&store, "alpha", &state, b"");
    fs::remove_file(blob_path(&store, &manifest.files[0].sha256)).unwrap();
    let error = expect_error(verify_checkpoint(&store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error}");
    assert!(
        error
            .message()
            .contains("the payload for a.txt is missing or is not a regular file"),
        "{error}"
    );
}

// WS-35: strict verify recomputes the bundle digest from
// member bytes read from blobs, so a manifest whose bundle
// digest is damaged passes bare verify and fails strict.
#[test]
fn strict_verify_recomputes_bundle_digests_from_blobs() {
    let base = temp_dir("strict-blobs");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("data/app.db", b"db bytes")]);
    checkpoint_with_options(
        &store,
        "alpha",
        &state,
        None,
        Some(b""),
        &declare(&["data/app.db"]),
        IngestSources::default(),
        v3_options(),
    )
    .unwrap();
    damage_manifest_json(&store, "alpha", 1, &|value| {
        value["databases"][0]["bundle_sha256"] = serde_json::json!(sha256_hex(b"not the bundle"));
    });
    verify_checkpoint(&store, "alpha", 1).unwrap();
    let error = expect_error(verify_checkpoint_strict(&store, "alpha", 1));
    assert!(matches!(error, Error::Corrupt(_)), "{error}");
    assert!(
        error
            .message()
            .contains("the bundle digest for data/app.db does not match"),
        "{error}"
    );
}

// WS-30: a large regular file streams into its blob and
// restores byte for byte, its recorded size the streamed
// count.
#[test]
fn large_file_streams_and_round_trips() {
    let base = temp_dir("large-file");
    let store = base.join("store");
    let mut bytes = Vec::new();
    for block in 0..48u32 {
        bytes.extend_from_slice(&block.to_le_bytes());
        bytes.extend_from_slice(&[0x5a; 65536]);
    }
    let state = make_state(&base.join("state"), &[("big.bin", &bytes)]);
    let manifest = checkpoint_v3(&store, "alpha", &state, b"");
    assert_eq!(manifest.files[0].size, bytes.len() as i128);
    let target = base.join("out");
    restore(&store, "alpha", 1, &target).unwrap();
    assert_eq!(fs::read(target.join("big.bin")).unwrap(), bytes);
}

// WS-30: a member whose bytes change while its copy runs
// refuses as changed during capture, and the refused
// member's bytes stand at no blob address, and no sequence
// is consumed. The staged reader serves altered bytes from
// the second read of the member, which is the copy's read:
// the first pass hashes the standing bytes, the copy
// streams the altered ones, and the bracket refuses.
#[test]
fn member_altered_during_its_copy_refuses_with_no_blob() {
    let base = temp_dir("member-altered-copy");
    let store = base.join("store");
    let seed = make_state(&base.join("seed"), &[("seed.txt", b"seed")]);
    checkpoint_v3(&store, "init", &seed, b"");
    let blobs_before = blob_count(&store);
    let state = make_state(
        &base.join("state"),
        &[("data/app.db", b"standing member bytes")],
    );
    let reader = StateTreeReader::altering_bytes_on_second_read(
        &state.join("data/app.db"),
        b"altered member bytes".to_vec(),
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
    assert!(
        error
            .message()
            .contains("the database at data/app.db changed during capture"),
        "{error}"
    );
    assert_eq!(blob_count(&store), blobs_before);
    assert!(!blob_path(&store, &sha256_hex(b"standing member bytes")).exists());
    assert!(!blob_path(&store, &sha256_hex(b"altered member bytes")).exists());
    // No sequence stands for the refused checkpoint. The
    // bracket's refusal lands inside the write, after the
    // session's checkpoints directory is created, as every
    // refusal inside a write does, so the session lists
    // empty rather than not standing at all.
    let infos = list_checkpoints(&store, "alpha").unwrap();
    assert!(infos.is_empty());
}

// WS-30: a member that vanishes while its copy runs refuses
// the same way, the staged reader failing the member's
// second read as if the file did not stand.
#[test]
fn member_dropped_during_its_copy_refuses() {
    let base = temp_dir("member-dropped-copy");
    let store = base.join("store");
    let seed = make_state(&base.join("seed"), &[("seed.txt", b"seed")]);
    checkpoint_v3(&store, "init", &seed, b"");
    let blobs_before = blob_count(&store);
    let state = make_state(
        &base.join("state"),
        &[("data/app.db", b"standing member bytes")],
    );
    let reader = StateTreeReader::dropping_on_second_read(&state.join("data/app.db"));
    let error = expect_error(checkpoint_with_databases_and_reader(
        &store,
        "alpha",
        &state,
        None,
        b"",
        &declare(&["data/app.db"]),
        &reader,
    ));
    assert!(
        error
            .message()
            .contains("the database at data/app.db changed during capture"),
        "{error}"
    );
    assert_eq!(blob_count(&store), blobs_before);
}

// WS-30: a sidecar appearing between the passes refuses the
// bundle, the second pass judging the standing set against
// the first. The staged reader reports the -wal standing
// from its second probe onward, which is the second pass's
// probe.
#[test]
fn sidecar_appearing_between_the_passes_refuses() {
    let base = temp_dir("sidecar-appearing");
    let store = base.join("store");
    let seed = make_state(&base.join("seed"), &[("seed.txt", b"seed")]);
    checkpoint_v3(&store, "init", &seed, b"");
    let blobs_before = blob_count(&store);
    let state = make_state(
        &base.join("state"),
        &[("data/app.db", b"standing member bytes")],
    );
    let reader = StateTreeReader::appearing_on_second_probe(&state.join("data/app.db-wal"), 4);
    let error = expect_error(checkpoint_with_databases_and_reader(
        &store,
        "alpha",
        &state,
        None,
        b"",
        &declare(&["data/app.db"]),
        &reader,
    ));
    assert!(
        error
            .message()
            .contains("the database at data/app.db changed during capture"),
        "{error}"
    );
    assert_eq!(blob_count(&store), blobs_before);
    assert!(!blob_path(&store, &sha256_hex(b"standing member bytes")).exists());
}

// WS-31: a restored /3 tree is byte whole, every
// materialized file stands writable at its normalized
// mode, and a restored database file can be opened and
// appended to, which a placement still sharing the blob's
// read-only mode or inode would refuse.
#[test]
fn restored_v3_tree_is_byte_whole_writable_and_appendable() {
    let base = temp_dir("restore-whole");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[
            ("a.txt", b"alpha"),
            ("sub/b.txt", b"nested"),
            ("data/app.db", b"db bytes"),
        ],
    );
    fs::create_dir_all(state.join("empty")).unwrap();
    checkpoint_with_options(
        &store,
        "alpha",
        &state,
        None,
        Some(b"memory"),
        &declare(&["data/app.db"]),
        IngestSources::default(),
        v3_options(),
    )
    .unwrap();
    let target = base.join("out");
    restore(&store, "alpha", 1, &target).unwrap();
    let mut expected = tree_bytes(&state);
    expected.remove("data/app.db-wal");
    let mut placed = tree_bytes(&target);
    placed.remove("wayside.env");
    placed.remove("wayside.memory");
    assert_eq!(placed, expected);
    assert!(target.join("empty").is_dir());
    #[cfg(unix)]
    {
        for rel in ["a.txt", "sub/b.txt", "data/app.db"] {
            assert_eq!(mode_of(&target.join(rel)), 0o644, "{rel}");
        }
    }
    let mut db = fs::OpenOptions::new()
        .append(true)
        .open(target.join("data/app.db"))
        .unwrap();
    use std::io::Write;
    db.write_all(b" appended").unwrap();
    drop(db);
    assert_eq!(
        fs::read(target.join("data/app.db")).unwrap(),
        b"db bytes appended"
    );
}

// WS-32: the executable bit is recorded on a file entry
// exactly when it stands on the captured file, and the
// restored file stands at 0o755, while a plain file records
// nothing and restores at 0o644.
#[cfg(unix)]
#[test]
fn executable_bit_is_recorded_and_restored() {
    use std::os::unix::fs::PermissionsExt;
    let base = temp_dir("executable-file");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("run.sh", b"#!/bin/sh\n"), ("plain.txt", b"plain")],
    );
    fs::set_permissions(state.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    let manifest = checkpoint_v3(&store, "alpha", &state, b"");
    let run = manifest
        .files
        .iter()
        .find(|entry| entry.path == "run.sh")
        .unwrap();
    let plain = manifest
        .files
        .iter()
        .find(|entry| entry.path == "plain.txt")
        .unwrap();
    assert!(run.executable);
    assert!(!plain.executable);
    let rendered = render_manifest(&manifest);
    assert!(rendered.contains("\"executable\": true"), "{rendered}");
    let target = base.join("out");
    restore(&store, "alpha", 1, &target).unwrap();
    assert_eq!(mode_of(&target.join("run.sh")), 0o755);
    assert_eq!(mode_of(&target.join("plain.txt")), 0o644);
}

// WS-32: the bit is recorded on a database member entry the
// same way, from the member file the walk classified.
#[cfg(unix)]
#[test]
fn executable_bit_is_recorded_on_a_database_member() {
    use std::os::unix::fs::PermissionsExt;
    let base = temp_dir("executable-member");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("data/app.db", b"db bytes")]);
    fs::set_permissions(state.join("data/app.db"), fs::Permissions::from_mode(0o700)).unwrap();
    let manifest = checkpoint_with_options(
        &store,
        "alpha",
        &state,
        None,
        Some(b""),
        &declare(&["data/app.db"]),
        IngestSources::default(),
        v3_options(),
    )
    .unwrap();
    assert!(manifest.databases[0].members[0].executable);
    let target = base.join("out");
    restore(&store, "alpha", 1, &target).unwrap();
    assert_eq!(mode_of(&target.join("data/app.db")), 0o755);
}

// WS-33: a tree under an ignored path is not read, not
// recorded, and not refused, so a symbolic link standing
// inside it never refuses the checkpoint the same tree
// refuses unignored.
#[test]
fn ignored_tree_holding_a_symlink_checkpoints_cleanly() {
    let base = temp_dir("ignore-symlink");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("a.txt", b"alpha"), ("ignored/inner.txt", b"inner")],
    );
    #[cfg(unix)]
    std::os::unix::fs::symlink("../a.txt", state.join("ignored/link")).unwrap();
    let options = CheckpointOptions {
        v3: true,
        ignore: declare(&["ignored"]),
        ..CheckpointOptions::default()
    };
    let manifest = checkpoint_with_options(
        &store,
        "alpha",
        &state,
        None,
        Some(b""),
        &[],
        IngestSources::default(),
        options,
    )
    .unwrap();
    assert_eq!(manifest.files.len(), 1);
    assert_eq!(manifest.files[0].path, "a.txt");
    #[cfg(unix)]
    {
        let error = expect_error(checkpoint_with_options(
            &store,
            "beta",
            &state,
            None,
            Some(b""),
            &[],
            IngestSources::default(),
            v3_options(),
        ));
        assert!(
            error.message().contains("symbolic link at ignored/link"),
            "{error}"
        );
    }
}

// WS-33: the .waysideignore lines and the named ignore
// paths compose by union, comment and blank lines in the
// file are skipped, and the ignore file itself is recorded
// as an ordinary payload.
#[test]
fn waysideignore_composes_with_named_ignore_rules() {
    let base = temp_dir("ignore-compose");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[
            ("a.txt", b"alpha"),
            ("from-file/x.txt", b"x"),
            ("from-option/y.txt", b"y"),
            (".waysideignore", b"# a comment\n\nfrom-file\n"),
        ],
    );
    let options = CheckpointOptions {
        v3: true,
        ignore: declare(&["from-option"]),
        ..CheckpointOptions::default()
    };
    let manifest = checkpoint_with_options(
        &store,
        "alpha",
        &state,
        None,
        Some(b""),
        &[],
        IngestSources::default(),
        options,
    )
    .unwrap();
    let paths: Vec<&str> = manifest
        .files
        .iter()
        .map(|entry| entry.path.as_str())
        .collect();
    assert_eq!(paths, vec![".waysideignore", "a.txt"]);
}

// WS-33: a declared database standing under an ignored
// path is refused as not standing in the recorded tree,
// through the standing declaration check.
#[test]
fn declared_database_under_an_ignored_path_refuses() {
    let base = temp_dir("ignore-database");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("ignored/app.db", b"db bytes")]);
    let options = CheckpointOptions {
        v3: true,
        ignore: declare(&["ignored"]),
        ..CheckpointOptions::default()
    };
    let error = expect_error(checkpoint_with_options(
        &store,
        "alpha",
        &state,
        None,
        Some(b""),
        &declare(&["ignored/app.db"]),
        IngestSources::default(),
        options,
    ));
    assert!(
        error
            .message()
            .contains("the declared database path ignored/app.db does not name a regular"),
        "{error}"
    );
}

// WS-33: an ignore path outside the recorded path rules
// refuses the checkpoint, from the named options and from
// the ignore file alike, the file form naming its line.
#[test]
fn ignore_rules_outside_the_recorded_path_rules_refuse() {
    let base = temp_dir("ignore-unsafe");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"alpha")]);
    let options = CheckpointOptions {
        v3: true,
        ignore: declare(&["../escape"]),
        ..CheckpointOptions::default()
    };
    let error = expect_error(checkpoint_with_options(
        &store,
        "alpha",
        &state,
        None,
        Some(b""),
        &[],
        IngestSources::default(),
        options,
    ));
    assert!(
        error
            .message()
            .contains("is not a safe relative path inside the state directory"),
        "{error}"
    );
    let state = make_state(
        &base.join("state-two"),
        &[
            ("a.txt", b"alpha"),
            (".waysideignore", b"fine\n../escape\n"),
        ],
    );
    let error = expect_error(checkpoint_with_options(
        &store,
        "beta",
        &state,
        None,
        Some(b""),
        &[],
        IngestSources::default(),
        v3_options(),
    ));
    assert!(error.message().contains("named on line 2"), "{error}");
}

// WS-29: one store holds /1, /2, and /3 checkpoints side by
// side, each read under its own format's rules by list,
// show, verify, restore, and rewind, and fork follows the
// store's standing, writing a /1 source's fork as /3 with
// its payloads entering the blob store and a /3 source's
// fork sharing the standing blobs.
#[test]
fn mixed_store_reads_each_format_by_its_own_rules() {
    let base = temp_dir("mixed-store");
    let store = base.join("store");
    let state_one = make_state(&base.join("state-one"), &[("one.txt", b"one")]);
    let first = checkpoint(&store, "alpha", &state_one, None, b"").unwrap();
    assert_eq!(first.format, "wayside-checkpoint/1");
    let state_two = make_state(
        &base.join("state-two"),
        &[("data/app.db", b"db bytes"), ("two.txt", b"two")],
    );
    let second = checkpoint_with_options(
        &store,
        "beta",
        &state_two,
        None,
        Some(b""),
        &declare(&["data/app.db"]),
        IngestSources::default(),
        CheckpointOptions::default(),
    )
    .unwrap();
    assert_eq!(second.format, "wayside-checkpoint/2");
    let third = checkpoint_v3(&store, "gamma", &state_two, b"");
    assert_eq!(third.format, "wayside-checkpoint/3");
    // A later checkpoint of the /1 session writes /3 on the
    // initialized store, so the session holds both formats.
    let fourth = checkpoint(&store, "alpha", &state_two, None, b"").unwrap();
    assert_eq!(fourth.format, "wayside-checkpoint/3");
    assert_eq!(list_checkpoints(&store, "alpha").unwrap().len(), 2);
    for (session, sequence) in [("alpha", 1), ("beta", 1), ("gamma", 1), ("alpha", 2)] {
        verify_checkpoint(&store, session, sequence).unwrap();
        show(&store, session, sequence).unwrap();
        let target = base.join(format!("out-{session}-{sequence}"));
        restore(&store, session, sequence, &target).unwrap();
        assert!(target.join("wayside.env").is_file());
    }
    let rewound = base.join("rewound");
    rewind(&store, "alpha", 1, &rewound).unwrap();
    assert_eq!(fs::read(rewound.join("one.txt")).unwrap(), b"one");
    // Fork of the /1 checkpoint writes /3 on this store.
    let blobs_before = blob_count(&store);
    let forked = fork(&store, "alpha", 1, "delta").unwrap();
    assert_eq!(forked.format, "wayside-checkpoint/3");
    assert!(blob_count(&store) > blobs_before);
    verify_checkpoint(&store, "delta", 1).unwrap();
    // Fork of the /3 checkpoint shares the standing blobs.
    let blobs_before = blob_count(&store);
    let forked = fork(&store, "gamma", 1, "epsilon").unwrap();
    assert_eq!(forked.format, "wayside-checkpoint/3");
    assert_eq!(blob_count(&store), blobs_before);
    let target = base.join("out-epsilon");
    restore(&store, "epsilon", 1, &target).unwrap();
    assert_eq!(fs::read(target.join("two.txt")).unwrap(), b"two");
}

// WS-29: a store written by the Python implementation
// stands readable beside /3 checkpoints written into it,
// its checkpoint verifying and restoring byte for byte
// after the store initializes.
#[test]
fn fixture_store_stays_readable_and_grows_a_v3_checkpoint() {
    let fixture = fixture_root("single-small-tree");
    let base = temp_dir("fixture-mixed");
    let store = base.join("store");
    copy_tree(&fixture.join("store"), &store);
    verify_checkpoint(&store, "alpha", 1).unwrap();
    let state = make_state(&base.join("state"), &[("fresh.txt", b"fresh")]);
    let manifest = checkpoint_v3(&store, "beta", &state, b"");
    assert_eq!(manifest.format, "wayside-checkpoint/3");
    verify_checkpoint(&store, "alpha", 1).unwrap();
    let target = base.join("out");
    restore(&store, "alpha", 1, &target).unwrap();
    let expected = tree_bytes(&fixture.join("expected-restore").join("alpha-1"));
    assert_eq!(tree_bytes(&target), expected);
}

// WS-27 and WS-31: the flagged overwrite of a /3 checkpoint
// replaces the target's entries, keeps a preserved path
// untouched, removes what the checkpoint does not record,
// and restores the executable mode through the exchange.
#[cfg(unix)]
#[test]
fn overwrite_of_a_v3_checkpoint_replaces_and_preserves() {
    let base = temp_dir("overwrite-v3");
    let store = base.join("store");
    let state = make_state(
        &base.join("state"),
        &[("run.sh", b"#!/bin/sh\nnew\n"), ("a.txt", b"new alpha")],
    );
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(state.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    checkpoint_v3(&store, "alpha", &state, b"");
    let target = base.join("target");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("a.txt"), b"old alpha").unwrap();
    fs::write(target.join("run.sh"), b"old script").unwrap();
    fs::write(target.join("keep.txt"), b"keep me").unwrap();
    fs::write(target.join("stale.txt"), b"remove me").unwrap();
    let options = RestoreOptions {
        overwrite: true,
        preserve: declare(&["keep.txt"]),
        ..RestoreOptions::default()
    };
    restore_with_options(&store, "alpha", 1, &target, &options).unwrap();
    assert_eq!(fs::read(target.join("a.txt")).unwrap(), b"new alpha");
    assert_eq!(
        fs::read(target.join("run.sh")).unwrap(),
        b"#!/bin/sh\nnew\n"
    );
    assert_eq!(mode_of(&target.join("run.sh")), 0o755);
    assert_eq!(fs::read(target.join("keep.txt")).unwrap(), b"keep me");
    assert!(!target.join("stale.txt").exists());
}

// WS-27 and WS-35: an overwrite refused at verification
// leaves the populated target byte for byte as it was
// found, because the damaged blob refuses before staging.
#[test]
fn overwrite_with_a_damaged_blob_leaves_the_target_untouched() {
    let base = temp_dir("overwrite-damaged");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"alpha bytes")]);
    let manifest = checkpoint_v3(&store, "alpha", &state, b"");
    let target = base.join("target");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("a.txt"), b"standing bytes").unwrap();
    fs::write(target.join("other.txt"), b"other").unwrap();
    let before = tree_bytes(&target);
    let blob = blob_path(&store, &manifest.files[0].sha256);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&blob, fs::Permissions::from_mode(0o644)).unwrap();
    }
    let mut bytes = fs::read(&blob).unwrap();
    bytes[0] ^= 0xff;
    fs::write(&blob, &bytes).unwrap();
    let options = RestoreOptions {
        overwrite: true,
        ..RestoreOptions::default()
    };
    let error = expect_error(restore_with_options(&store, "alpha", 1, &target, &options));
    assert!(matches!(error, Error::Corrupt(_)), "{error}");
    assert_eq!(tree_bytes(&target), before);
}

// WS-29 and WS-34 on the command line: the v3 options round
// trip through the CLI, and a lease epoch that is not an
// integer is refused at the parser with the typed exit.
#[test]
fn cli_checkpoint_v3_options_round_trip() {
    let base = temp_dir("cli-v3");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("a.txt", b"alpha")]);
    let run = run_cli(
        &store,
        &[
            "checkpoint",
            "--state",
            state.to_str().unwrap(),
            "--v3",
            "--note",
            "via the cli",
            "--lease-epoch",
            "7",
            "alpha",
        ],
    );
    assert_eq!(run.status, 0, "{}", run.stderr);
    let shown = run_cli(&store, &["show", "alpha", "1"]);
    assert_eq!(shown.status, 0, "{}", shown.stderr);
    assert!(shown
        .stdout
        .contains("\"format\": \"wayside-checkpoint/3\""));
    assert!(shown.stdout.contains("\"lease_epoch\": 7"));
    assert!(shown.stdout.contains("\"note\": \"via the cli\""));
    let bad = run_cli(
        &store,
        &[
            "checkpoint",
            "--state",
            state.to_str().unwrap(),
            "--lease-epoch",
            "not-an-integer",
            "beta",
        ],
    );
    assert_eq!(bad.status, 2, "{}", bad.stderr);
    assert!(bad.stderr.contains("invalid lease epoch"), "{}", bad.stderr);
    // The manifest the CLI wrote stands at the path the
    // library reads.
    assert!(manifest_path(&store, "alpha", 1).is_file());
}

// WS-30: the bracket's readings are the only readings of a
// member on the /3 path. The staged reader serves altered
// bytes from the member's fourth read onward, a read only a
// whole-buffer proof running beside the bracket would ever
// make, the proof's two readings pushing the bracket's copy
// to fourth. The capture succeeds and records the standing
// bytes, so no fourth read happened: Pass 1, the copy, and
// Pass 2 are the member's three readings, and they are the
// proof's two readings of WS-30.
#[test]
fn bracket_readings_are_the_only_member_readings() {
    let base = temp_dir("bracket-only-readings");
    let store = base.join("store");
    let seed = make_state(&base.join("seed"), &[("seed.txt", b"seed")]);
    checkpoint_v3(&store, "init", &seed, b"");
    let state = make_state(
        &base.join("state"),
        &[("data/app.db", b"standing member bytes")],
    );
    let reader = StateTreeReader::altering_bytes_on_fourth_read(
        &state.join("data/app.db"),
        b"altered member bytes".to_vec(),
    );
    let manifest = checkpoint_with_databases_and_reader(
        &store,
        "alpha",
        &state,
        None,
        b"",
        &declare(&["data/app.db"]),
        &reader,
    )
    .unwrap();
    assert_eq!(
        manifest.databases[0].members[0].sha256,
        sha256_hex(b"standing member bytes")
    );
    assert!(blob_path(&store, &sha256_hex(b"standing member bytes")).exists());
    assert!(!blob_path(&store, &sha256_hex(b"altered member bytes")).exists());
}
