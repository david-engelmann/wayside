//! The inspection pins of WS-S4: the widened comparison
//! (WS-41), structured output and the version flag and the
//! store environment fallback (WS-42), and shell completions
//! (WS-43).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use wayside::{
    checkpoint_with_options, compare_checkpoints, compare_checkpoints_full, compare_sessions,
    CheckpointOptions, DatabaseStanding, IngestSources,
};
mod common;

use common::{declare, make_state, run_cli, sha256_hex};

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
    checkpoint_full(
        &store, "alpha", &state_a, &env, b"memory", &databases, false,
    );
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
    checkpoint_full(
        &store,
        "alpha",
        &state_one,
        &env_one,
        b"mem-one",
        &[],
        false,
    );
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
    checkpoint_full(
        &store,
        "alpha",
        &state_two,
        &env_two,
        b"mem-two",
        &[],
        false,
    );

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

struct RawOutput {
    status: i32,
    stdout: String,
    stderr: String,
}

/// Run the CLI with no --store named, the WAYSIDE_STORE
/// variable set to the given value where one is given and
/// removed where none is, for the fallback pins.
fn run_raw(args: &[&str], env_store: Option<&str>) -> RawOutput {
    let mut command = Command::new(env!("CARGO_BIN_EXE_wayside"));
    command.args(args).env_remove("WAYSIDE_STORE");
    if let Some(value) = env_store {
        command.env("WAYSIDE_STORE", value);
    }
    let output = command.output().unwrap();
    RawOutput {
        status: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn parse_json(text: &str) -> serde_json::Value {
    serde_json::from_str(text)
        .unwrap_or_else(|error| panic!("the --json output does not parse: {error}\n{text}"))
}

#[test]
fn json_documents_carry_the_facts_of_the_text_output() {
    let base = temp_dir("json-documents");
    let store = base.join("store");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    let state_text = state.to_str().unwrap().to_string();
    let out = run_cli(
        &store,
        &["checkpoint", "alpha", "--state", &state_text, "--json"],
    );
    assert_eq!(out.status, 0, "stderr: {}", out.stderr);
    let doc = parse_json(&out.stdout);
    assert_eq!(doc["session"], "alpha");
    assert_eq!(doc["sequence"], 1);
    let out = run_cli(&store, &["checkpoint", "alpha", "--state", &state_text]);
    assert_eq!(out.stdout, "session alpha checkpoint 2\n");

    let text_list = run_cli(&store, &["list", "alpha"]);
    let json_list = run_cli(&store, &["list", "alpha", "--json"]);
    assert_eq!(json_list.status, 0, "stderr: {}", json_list.stderr);
    let doc = parse_json(&json_list.stdout);
    let entries = doc.as_array().unwrap();
    assert_eq!(entries.len(), 2);
    let text_lines: Vec<&str> = text_list.stdout.lines().collect();
    for (index, entry) in entries.iter().enumerate() {
        let parts: Vec<&str> = text_lines[index].splitn(2, ' ').collect();
        assert_eq!(
            entry["sequence"].as_i64().unwrap(),
            parts[0].parse::<i64>().unwrap()
        );
        assert_eq!(entry["created_at"], parts[1]);
    }

    let text_show = run_cli(&store, &["show", "alpha", "1"]);
    let json_show = run_cli(&store, &["show", "alpha", "1", "--json"]);
    assert_eq!(
        json_show.stdout, text_show.stdout,
        "show under --json prints the manifest document itself"
    );

    let out = run_cli(&store, &["verify", "alpha", "1", "--json"]);
    let doc = parse_json(&out.stdout);
    assert_eq!(doc["session"], "alpha");
    assert_eq!(doc["sequence"], 1);
    assert_eq!(doc["verified"], true);

    let target = base.join("target");
    let target_text = target.to_str().unwrap().to_string();
    let out = run_cli(
        &store,
        &["restore", "alpha", "1", "--target", &target_text, "--json"],
    );
    assert_eq!(out.status, 0, "stderr: {}", out.stderr);
    let doc = parse_json(&out.stdout);
    assert_eq!(doc["session"], "alpha");
    assert_eq!(doc["sequence"], 1);
    assert_eq!(doc["target"], target_text);

    let target_two = base.join("target-two");
    let target_two_text = target_two.to_str().unwrap().to_string();
    let out = run_cli(
        &store,
        &[
            "rewind",
            "alpha",
            "1",
            "--target",
            &target_two_text,
            "--json",
        ],
    );
    assert_eq!(out.status, 0, "stderr: {}", out.stderr);
    let doc = parse_json(&out.stdout);
    assert_eq!(doc["sequence"], 1);
    assert_eq!(doc["target"], target_two_text);

    let out = run_cli(&store, &["fork", "alpha", "1", "beta", "--json"]);
    assert_eq!(out.status, 0, "stderr: {}", out.stderr);
    let doc = parse_json(&out.stdout);
    assert_eq!(doc["session"], "alpha");
    assert_eq!(doc["sequence"], 1);
    assert_eq!(doc["new_session"], "beta");
    assert_eq!(doc["new_sequence"], 1);

    let out = run_cli(&store, &["sessions", "--json"]);
    let doc = parse_json(&out.stdout);
    let sessions = doc.as_array().unwrap();
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0]["session"], "alpha");
    assert_eq!(sessions[0]["checkpoints"], 2);
    assert_eq!(sessions[0]["newest"], 2);
    assert_eq!(sessions[1]["session"], "beta");
    assert_eq!(sessions[1]["checkpoints"], 1);

    let out = run_cli(&store, &["prune", "alpha", "--sequence", "2", "--json"]);
    assert_eq!(out.status, 0, "stderr: {}", out.stderr);
    let doc = parse_json(&out.stdout);
    assert_eq!(doc["session"], "alpha");
    assert_eq!(doc["removed"], serde_json::json!([2]));
}

#[test]
fn json_compare_and_gc_documents() {
    let base = temp_dir("json-compare-gc");
    let store = base.join("store");
    let env = env_of(&[("K", "V")]);
    let databases = declare(&["data.db"]);
    let state_one = make_state(
        &base.join("state-one"),
        &[("data.db", b"one"), ("plain.txt", b"plain one")],
    );
    checkpoint_full(
        &store, "alpha", &state_one, &env, b"mem-one", &databases, true,
    );
    let state_two = make_state(
        &base.join("state-two"),
        &[("data.db", b"two"), ("plain.txt", b"plain two")],
    );
    checkpoint_full(
        &store, "alpha", &state_two, &env, b"mem-two", &databases, true,
    );
    let out = run_cli(&store, &["compare", "alpha", "1", "2", "--json"]);
    assert_eq!(out.status, 0, "stderr: {}", out.stderr);
    let doc = parse_json(&out.stdout);
    assert_eq!(doc["session"], "alpha");
    assert_eq!(doc["second_session"], "alpha");
    assert_eq!(doc["first"], 1);
    assert_eq!(doc["second"], 2);
    assert_eq!(doc["databases"][0]["path"], "data.db");
    assert_eq!(doc["databases"][0]["standing"], "different");
    assert!(
        doc.get("files").is_none(),
        "the plain document carries no full sections"
    );
    let out = run_cli(&store, &["compare", "--full", "alpha", "1", "2", "--json"]);
    assert_eq!(out.status, 0, "stderr: {}", out.stderr);
    let doc = parse_json(&out.stdout);
    assert_eq!(doc["files"][0]["path"], "plain.txt");
    assert_eq!(doc["files"][0]["standing"], "different");
    assert_eq!(doc["env"][0]["key"], "K");
    assert_eq!(doc["env"][0]["standing"], "equal");
    assert_eq!(doc["memory"]["standing"], "different");
    assert_eq!(doc["directories"], serde_json::json!([]));

    // An orphan blob for the sweep to report on.
    let orphan = b"orphan-content";
    let sha = sha256_hex(orphan);
    let blob = store.join("blobs").join(&sha[..2]).join(&sha[2..]);
    fs::create_dir_all(blob.parent().unwrap()).unwrap();
    fs::write(&blob, orphan).unwrap();
    let out = run_cli(&store, &["gc", "--json"]);
    assert_eq!(out.status, 0, "stderr: {}", out.stderr);
    let doc = parse_json(&out.stdout);
    assert_eq!(doc["removed"], 1);
    assert_eq!(doc["bytes_reclaimed"], orphan.len() as u64);
    assert_eq!(doc["foreign"], serde_json::json!([]));
    assert!(
        !blob.exists(),
        "the sweep ran under --json as it does in text"
    );
}

#[test]
fn version_prints_the_manifest_version_with_no_store() {
    let manifest_text =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).unwrap();
    let version = manifest_text
        .lines()
        .find(|line| line.starts_with("version = "))
        .and_then(|line| line.split('"').nth(1))
        .expect("the package manifest carries a version");
    let out = run_raw(&["--version"], None);
    assert_eq!(out.status, 0, "stderr: {}", out.stderr);
    assert_eq!(out.stdout, format!("wayside {version}\n"));
    let out = run_raw(&["--version=1.0"], None);
    assert_ne!(out.status, 0, "an inline value on --version refuses");
}

#[test]
fn store_fallback_precedence() {
    let base = temp_dir("store-fallback");
    let store_a = base.join("store-a");
    let store_b = base.join("store-b");
    let state = make_state(&base.join("state"), &[("work.txt", b"one")]);
    let env = env_of(&[("K", "V")]);
    checkpoint_full(&store_a, "alpha", &state, &env, b"memory", &[], false);
    checkpoint_full(&store_b, "beta", &state, &env, b"memory", &[], false);
    let a_text = store_a.to_str().unwrap().to_string();
    let b_text = store_b.to_str().unwrap().to_string();
    // The variable alone supplies the store.
    let out = run_raw(&["sessions"], Some(&a_text));
    assert_eq!(out.status, 0, "stderr: {}", out.stderr);
    assert_eq!(out.stdout, "alpha 1 1\n");
    // The option wins over the variable.
    let out = run_raw(&["--store", &b_text, "sessions"], Some(&a_text));
    assert_eq!(out.status, 0, "stderr: {}", out.stderr);
    assert_eq!(out.stdout, "beta 1 1\n");
    // An empty variable counts as unset, and the refusal
    // names both.
    let out = run_raw(&["sessions"], Some(""));
    assert_eq!(out.status, 2);
    assert!(
        out.stderr
            .contains("the following arguments are required: --store or WAYSIDE_STORE"),
        "the refusal names both: {}",
        out.stderr
    );
    let out = run_raw(&["sessions"], None);
    assert_eq!(out.status, 2);
    assert!(
        out.stderr.contains("--store or WAYSIDE_STORE"),
        "the refusal names both: {}",
        out.stderr
    );
}

#[test]
fn completions_scripts_carry_every_command_word_and_long_option() {
    // The command words and long options of the parser's
    // tables, mirrored here so the pin fails when a script
    // and the tables drift apart in either direction of the
    // edit that forgets the other.
    const COMMAND_WORDS: [&str; 12] = [
        "checkpoint",
        "restore",
        "rewind",
        "fork",
        "list",
        "show",
        "verify",
        "compare",
        "gc",
        "prune",
        "sessions",
        "completions",
    ];
    const LONG_OPTIONS: [&str; 24] = [
        "--store",
        "--help",
        "--version",
        "--state",
        "--memory",
        "--env",
        "--database",
        "--from-env-file",
        "--ignore",
        "--note",
        "--lease-epoch",
        "--resume",
        "--v3",
        "--json",
        "--target",
        "--preserve",
        "--env-out",
        "--memory-out",
        "--overwrite",
        "--strict",
        "--full",
        "--dry-run",
        "--sequence",
        "--keep-last",
    ];
    for shell in ["bash", "zsh"] {
        // No store is named and the variable is removed, so a
        // zero exit here proves the exemption of WS-43.
        let out = run_raw(&["completions", shell], None);
        assert_eq!(out.status, 0, "stderr: {}", out.stderr);
        for word in COMMAND_WORDS {
            assert!(
                out.stdout.contains(word),
                "the {shell} script misses the command word {word}"
            );
        }
        for option in LONG_OPTIONS {
            assert!(
                out.stdout.contains(option),
                "the {shell} script misses the long option {option}"
            );
        }
    }
}

#[test]
fn completions_refuses_an_uncarried_shell() {
    let out = run_raw(&["completions", "fish"], None);
    assert_eq!(out.status, 2);
    assert!(
        out.stderr.contains("invalid choice")
            && out.stderr.contains("'bash'")
            && out.stderr.contains("'zsh'"),
        "an uncarried shell refuses as an invalid choice naming the carried shells: {}",
        out.stderr
    );
}

#[test]
fn compare_plain_output_and_model_stand_as_before() {
    let base = temp_dir("compare-plain");
    let store = base.join("store");
    let env = env_of(&[("K", "V")]);
    let databases = declare(&["data.db"]);
    let state_one = make_state(&base.join("state-one"), &[("data.db", b"one")]);
    checkpoint_full(
        &store, "alpha", &state_one, &env, b"memory", &databases, false,
    );
    let state_two = make_state(&base.join("state-two"), &[("data.db", b"two")]);
    checkpoint_full(
        &store, "alpha", &state_two, &env, b"memory", &databases, false,
    );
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
