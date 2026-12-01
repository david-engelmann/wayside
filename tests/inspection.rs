//! The inspection pins of WS-S4: the widened comparison
//! (WS-41), structured output and the version flag and the
//! store environment fallback (WS-42), and shell completions
//! (WS-43).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use wayside::{
    checkpoint_with_options, compare_checkpoints, compare_checkpoints_full, compare_sessions,
    CheckpointOptions, DatabaseStanding, IngestSources,
};
mod common;

use common::{declare, make_state, run_cli};

fn temp_dir(tag: &str) -> PathBuf {
    common::temp_dir("wayside-inspection", tag)
}

fn env_of(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

fn checkpoint_full(
    store: &Path,
    session: &str,
    state: &Path,
    env: &BTreeMap<String, String>,
    memory: &[u8],
    databases: &[String],
    v3: bool,
) -> wayside::Manifest {
    checkpoint_with_options(
        store,
        session,
        state,
        Some(env),
        Some(memory),
        databases,
        IngestSources::default(),
        CheckpointOptions {
            v3,
            ..CheckpointOptions::default()
        },
    )
    .unwrap()
}

#[test]
fn compare_across_sessions_by_colon_targets() {
    let base = temp_dir("compare-colon");
    let store = base.join("store");
    let env = env_of(&[("K", "V")]);
    let databases = declare(&["data.db"]);
    let state_a = make_state(&base.join("state-a"), &[("data.db", b"alpha db")]);
    checkpoint_full(&store, "alpha", &state_a, &env, b"memory", &databases, false);
    let state_b = make_state(&base.join("state-b"), &[("data.db", b"beta db")]);
    checkpoint_full(&store, "beta", &state_b, &env, b"memory", &databases, false);
    let comparison = compare_sessions(&store, "alpha", 1, "beta", 1, false).unwrap();
    assert_eq!(comparison.session, "alpha");
    assert_eq!(comparison.second_session, "beta");
    assert_eq!(comparison.databases.len(), 1);
    assert_eq!(
        comparison.databases[0].standing,
        DatabaseStanding::Different
    );
    let out = run_cli(&store, &["compare", "alpha:1", "beta:1"]);
    assert_eq!(out.status, 0, "stderr: {}", out.stderr);
    assert_eq!(out.stdout, "data.db different\n");
    let out = run_cli(&store, &["compare", "alpha:1", "alpha:1"]);
    assert_eq!(out.status, 0, "stderr: {}", out.stderr);
    assert_eq!(out.stdout, "data.db equal\n");
}

#[test]
fn compare_colon_target_refusals_are_in_the_invalid_name_family() {
    let base = temp_dir("compare-colon-refusals");
    let store = base.join("store");
    let env = env_of(&[("K", "V")]);
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    checkpoint_full(&store, "alpha", &state, &env, b"memory", &[], false);
    let out = run_cli(&store, &["compare", "Bad_Session:1", "alpha:1"]);
    assert_ne!(out.status, 0);
    assert!(
        out.stderr.contains("invalid session id"),
        "a bad session part refuses in the InvalidName family: {}",
        out.stderr
    );
    let out = run_cli(&store, &["compare", "alpha:x", "alpha:1"]);
    assert_ne!(out.status, 0);
    assert!(
        out.stderr.contains("invalid sequence"),
        "a bad sequence part refuses in the InvalidName family: {}",
        out.stderr
    );
    let out = run_cli(&store, &["compare", "alpha", "alpha:1"]);
    assert_ne!(out.status, 0);
    assert!(
        out.stderr.contains("invalid compare target"),
        "a target with no colon refuses in the InvalidName family: {}",
        out.stderr
    );
}

#[test]
fn compare_full_sections_judge_as_stated() {
    let base = temp_dir("compare-full");
    let store = base.join("store");
    let state_one = make_state(
        &base.join("state-one"),
        &[
            ("same.txt", b"same"),
            ("changed.txt", b"one"),
            ("gone.txt", b"gone"),
        ],
    );
    fs::create_dir_all(state_one.join("empty-a")).unwrap();
    fs::create_dir_all(state_one.join("shared-empty")).unwrap();
    let env_one = env_of(&[("A", "apple"), ("B", "berry")]);
    checkpoint_full(&store, "alpha", &state_one, &env_one, b"mem-one", &[], false);
    let state_two = make_state(
        &base.join("state-two"),
        &[
            ("same.txt", b"same"),
            ("changed.txt", b"two"),
            ("new.txt", b"new"),
        ],
    );
    fs::create_dir_all(state_two.join("empty-b")).unwrap();
    fs::create_dir_all(state_two.join("shared-empty")).unwrap();
    let env_two = env_of(&[("A", "apple"), ("B", "cherry"), ("C", "date")]);
    checkpoint_full(&store, "alpha", &state_two, &env_two, b"mem-two", &[], false);

    let comparison = compare_checkpoints_full(&store, "alpha", 1, 2).unwrap();
    let file_standings: Vec<(&str, &DatabaseStanding)> = comparison
        .files
        .iter()
        .map(|entry| (entry.path.as_str(), &entry.standing))
        .collect();
    assert_eq!(
        file_standings,
        vec![
            ("changed.txt", &DatabaseStanding::Different),
            ("gone.txt", &DatabaseStanding::OnlyFirst),
            ("new.txt", &DatabaseStanding::OnlySecond),
            ("same.txt", &DatabaseStanding::Equal),
        ]
    );
    let env_standings: Vec<(&str, &DatabaseStanding)> = comparison
        .env
        .iter()
        .map(|entry| (entry.key.as_str(), &entry.standing))
        .collect();
    assert_eq!(
        env_standings,
        vec![
            ("A", &DatabaseStanding::Equal),
            ("B", &DatabaseStanding::Different),
            ("C", &DatabaseStanding::OnlySecond),
        ]
    );
    assert_eq!(
        comparison.memory.as_ref().unwrap().standing,
        DatabaseStanding::Different
    );
    let dir_standings: Vec<(&str, &DatabaseStanding)> = comparison
        .directories
        .iter()
        .map(|entry| (entry.path.as_str(), &entry.standing))
        .collect();
    assert_eq!(
        dir_standings,
        vec![
            ("empty-a", &DatabaseStanding::OnlyFirst),
            ("empty-b", &DatabaseStanding::OnlySecond),
            ("shared-empty", &DatabaseStanding::Equal),
        ],
        "a directory recorded on both sides stands equal, never different"
    );
    let out = run_cli(&store, &["compare", "--full", "alpha", "1", "2"]);
    assert_eq!(out.status, 0, "stderr: {}", out.stderr);
    assert_eq!(
        out.stdout,
        "file changed.txt different\n\
         file gone.txt recorded on checkpoint 1 only\n\
         file new.txt recorded on checkpoint 2 only\n\
         file same.txt equal\n\
         env A equal\n\
         env B different\n\
         env C recorded on checkpoint 2 only\n\
         memory different\n\
         directory empty-a recorded on checkpoint 1 only\n\
         directory empty-b recorded on checkpoint 2 only\n\
         directory shared-empty equal\n"
    );
    for value in ["apple", "berry", "cherry", "date"] {
        assert!(
            !out.stdout.contains(value),
            "compare reports env standings and never a value: {value}"
        );
    }
}

#[cfg(unix)]
#[test]
fn compare_full_executable_flag_counts_only_between_v3_records() {
    use std::os::unix::fs::PermissionsExt;
    let base = temp_dir("compare-exec");
    let store = base.join("store");
    let env = env_of(&[("K", "V")]);
    let state = make_state(&base.join("state"), &[("tool.sh", b"echo hi")]);
    let tool = state.join("tool.sh");
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
    checkpoint_full(&store, "alpha", &state, &env, b"memory", &[], false);
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o644)).unwrap();
    checkpoint_full(&store, "alpha", &state, &env, b"memory", &[], true);
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
    checkpoint_full(&store, "alpha", &state, &env, b"memory", &[], true);
    let mixed = compare_checkpoints_full(&store, "alpha", 1, 2).unwrap();
    assert_eq!(
        mixed.files[0].standing,
        DatabaseStanding::Equal,
        "the flag is no part of the standing where one side is not /3"
    );
    let both_v3 = compare_checkpoints_full(&store, "alpha", 2, 3).unwrap();
    assert_eq!(
        both_v3.files[0].standing,
        DatabaseStanding::Different,
        "the flag moves the standing where both sides are /3"
    );
}

#[test]
fn compare_plain_output_and_model_stand_as_before() {
    let base = temp_dir("compare-plain");
    let store = base.join("store");
    let env = env_of(&[("K", "V")]);
    let databases = declare(&["data.db"]);
    let state_one = make_state(&base.join("state-one"), &[("data.db", b"one")]);
    checkpoint_full(&store, "alpha", &state_one, &env, b"memory", &databases, false);
    let state_two = make_state(&base.join("state-two"), &[("data.db", b"two")]);
    checkpoint_full(&store, "alpha", &state_two, &env, b"memory", &databases, false);
    let comparison = compare_checkpoints(&store, "alpha", 1, 2).unwrap();
    assert_eq!(comparison.second_session, "alpha");
    assert!(
        comparison.files.is_empty()
            && comparison.env.is_empty()
            && comparison.memory.is_none()
            && comparison.directories.is_empty(),
        "the plain model carries the added sections empty"
    );
    let out = run_cli(&store, &["compare", "alpha", "1", "2"]);
    assert_eq!(out.status, 0, "stderr: {}", out.stderr);
    assert_eq!(out.stdout, "data.db different\n");
}
