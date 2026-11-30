//! The setup pins, translated from the Python setup suite the repo
//! was seeded with, brought up to the current fleet standard. Each
//! test names the same fact its Python original named, with the
//! strengthenings the fleet folded in after wayside's Round 1
//! suite was written, three of them landing with this port: the
//! job level if false pin, the wrong arc label pin, and the CI
//! credential hygiene pin. Two facts changed with the Rust
//! conversion and the
//! change is stated where it lands. The CI gate commands are the
//! Rust gate commands of amended obligation S2, and the contract
//! substance pin asserts the amended S2 phrases.

use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};
mod common;

fn temp_dir(tag: &str) -> PathBuf {
    common::temp_dir("wayside-setup-test", tag)
}

const MARKER: &str = "<!-- repo annex below this line -->";
const GATE_COMMAND: &str = "cargo test";
const SCAN_COMMAND: &str = "cargo run --bin codepoint_scan";
const FMT_COMMAND: &str = "cargo fmt --check";
const CLIPPY_COMMAND: &str = "cargo clippy --all-targets -- -D warnings";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(name: &str) -> String {
    std::fs::read_to_string(root().join(name)).unwrap()
}

#[test]
fn seed_files_exist() {
    for name in ["README.md", "LICENSE", ".gitignore"] {
        assert!(root().join(name).is_file(), "{name}");
    }
}

#[test]
fn license_starts_with_mit_heading() {
    assert!(read("LICENSE").starts_with("MIT License\n"));
}

#[test]
fn bindings_license_matches_root_license() {
    assert_eq!(read("bindings/LICENSE"), read("LICENSE"));
}

#[test]
fn agents_has_marker_and_wayside_annex_below_it() {
    let text = read("AGENTS.md");
    assert!(text.contains(MARKER));
    let annex = text.split(MARKER).nth(1).unwrap();
    assert!(annex.contains("wayside"));
    assert!(annex.contains("CONTRACT.md"));
    assert!(annex.contains("remembers where everything was"));
}

#[test]
fn agents_canonical_part_carries_program_headings() {
    let text = read("AGENTS.md");
    let canonical = text.split(MARKER).next().unwrap();
    assert!(canonical.starts_with("# AGENTS.md\n"));
    assert!(canonical.contains("## The round discipline"));
    assert!(canonical.contains("## Contract first"));
    assert!(canonical.contains("39 repo storefront perfection program"));
}

#[test]
fn contract_names_five_setup_obligations() {
    let text = read("CONTRACT.md");
    for name in ["S1", "S2", "S3", "S4", "S5"] {
        assert!(
            text.contains(&format!("Obligation {name} covers")),
            "{name}"
        );
    }
    assert!(!text.contains("Obligation S6"));
}

fn status_section(text: &str) -> &str {
    let start = text.find("\n## Status\n").unwrap() + "\n## Status\n".len();
    let rest = &text[start..];
    match rest.find("\n## ") {
        Some(end) => &rest[..end],
        None => rest,
    }
}

#[test]
fn readme_status_states_one_hundred_of_one_hundred() {
    let text = read("README.md");
    assert!(text.contains("## Status"));
    let status = status_section(&text);
    // The full sentence, never the bare count, because the
    // bare count is a substring of every two digit count that
    // ends in the same digit and a pin on it would pass over
    // a wrong statement of the closed rounds.
    assert!(status.contains("Closed perfection rounds are 100 of 100."));
    assert!(status.contains("a9bdc896322b1787d0719d6a76baaf1d91ef8860"));
}

fn if_value_is_false(line: &str) -> bool {
    let Some(value) = line.strip_prefix("if:") else {
        return false;
    };
    let value = value.trim();
    let value = match value.strip_prefix("${{").and_then(|v| v.strip_suffix("}}")) {
        Some(inner) => inner.trim(),
        None => value,
    };
    value.trim_matches(|c| c == '\'' || c == '"').to_lowercase() == "false"
}

fn flush_step(step_lines: &mut Vec<String>, commands: &mut Vec<String>) {
    if step_lines.is_empty() {
        return;
    }
    let mut disabled = false;
    let mut runs = Vec::new();
    for stripped in step_lines.iter() {
        if if_value_is_false(stripped) {
            disabled = true;
        }
        if let Some(pos) = stripped.find("run:") {
            runs.push(stripped[pos + "run:".len()..].trim().to_string());
        }
    }
    if !disabled {
        commands.extend(runs);
    }
    step_lines.clear();
}

fn job_commands(ci_text: &str, job_name: &str) -> Vec<String> {
    let header = format!("{job_name}:");
    let mut commands = Vec::new();
    let mut step_lines: Vec<String> = Vec::new();
    let mut in_steps = false;
    let mut in_target_job = false;
    let mut job_disabled = false;
    for line in ci_text.lines() {
        let stripped = line.trim();
        if stripped.starts_with('#') {
            continue;
        }
        let is_job_header = line.starts_with("  ")
            && !line.starts_with("    ")
            && stripped.ends_with(':')
            && !stripped.contains(' ');
        if is_job_header {
            if stripped == header {
                in_target_job = true;
                in_steps = false;
                continue;
            }
            if in_target_job {
                break;
            }
        }
        if !in_target_job {
            continue;
        }
        if !in_steps && stripped.starts_with("if:") {
            if if_value_is_false(stripped) {
                job_disabled = true;
            }
            continue;
        }
        if stripped == "steps:" {
            in_steps = true;
            continue;
        }
        if in_steps && stripped.starts_with("- ") {
            flush_step(&mut step_lines, &mut commands);
            step_lines.push(stripped[2..].trim().to_string());
            continue;
        }
        if in_steps {
            step_lines.push(stripped.to_string());
        }
    }
    flush_step(&mut step_lines, &mut commands);
    if job_disabled {
        return Vec::new();
    }
    commands
}

fn run_commands(ci_text: &str) -> Vec<String> {
    job_commands(ci_text, "test")
}

#[test]
fn ci_runs_the_local_gate_commands() {
    let commands = run_commands(&read(".github/workflows/ci.yml"));
    assert!(commands.iter().any(|c| c == GATE_COMMAND));
    assert!(commands.iter().any(|c| c == SCAN_COMMAND));
    assert!(commands.iter().any(|c| c == FMT_COMMAND));
    assert!(commands.iter().any(|c| c == CLIPPY_COMMAND));
}

#[test]
fn ci_runs_the_cross_platform_gate_on_macos_and_windows() {
    let text = read(".github/workflows/ci.yml");
    let raw_block = text
        .split("\n  cross-platform:\n")
        .nth(1)
        .expect("cross-platform job exists");
    let mut job_lines = Vec::new();
    for line in raw_block.lines() {
        let stripped = line.trim();
        if stripped.starts_with('#') {
            continue;
        }
        if line.starts_with("  ")
            && !line.starts_with("    ")
            && stripped.ends_with(':')
            && !stripped.contains(' ')
        {
            break;
        }
        job_lines.push(stripped);
    }
    let active_block = job_lines.join("\n");
    assert!(active_block.contains("fail-fast: false"));
    assert!(active_block.contains("macos-latest"));
    assert!(active_block.contains("windows-latest"));
    let commands = job_commands(&text, "cross-platform");
    assert!(commands.iter().any(|c| c == GATE_COMMAND));
    assert!(commands.iter().any(|c| c == SCAN_COMMAND));
    assert!(commands.iter().any(|c| c == FMT_COMMAND));
    assert!(commands.iter().any(|c| c == CLIPPY_COMMAND));

    let job_head = "  cross-platform:\n    strategy:";
    assert!(text.contains(job_head));
    for flag in ["false", "\"false\""] {
        let disabled = text.replace(
            job_head,
            &format!("  cross-platform:\n    if: {flag}\n    strategy:"),
        );
        assert!(job_commands(&disabled, "cross-platform").is_empty());
    }
}

#[test]
fn ci_carries_the_msrv_leg_at_the_manifest_floor() {
    let text = read(".github/workflows/ci.yml");
    let job_head = "  msrv:\n    runs-on: ubuntu-latest";
    assert!(text.contains(job_head));
    let commands = job_commands(&text, "msrv");
    assert!(commands
        .iter()
        .any(|c| c == "cargo check --workspace --locked --all-targets"));
    // The leg pins the toolchain the manifest floor names: the
    // msrv job block carries toolchain 1.89.0 and the manifest
    // states rust-version 1.89 (WS-25).
    let block = text
        .split("\n  msrv:\n")
        .nth(1)
        .expect("msrv job exists")
        .split("\n  binding:\n")
        .next()
        .unwrap();
    assert!(block.contains("toolchain: \"1.89.0\""), "{block}");
    assert!(read("Cargo.toml").contains("rust-version = \"1.89\""));
    for flag in ["false", "\"false\""] {
        let disabled = text.replace(
            job_head,
            &format!("  msrv:\n    if: {flag}\n    runs-on: ubuntu-latest"),
        );
        assert!(job_commands(&disabled, "msrv").is_empty());
    }
}

#[test]
fn ci_runs_the_binding_smoke_across_the_python_matrix() {
    let text = read(".github/workflows/ci.yml");
    let block = text
        .split("\n  binding-matrix:\n")
        .nth(1)
        .expect("binding-matrix job exists");
    assert!(block.contains("fail-fast: false"));
    assert!(block.contains("runs-on: ubuntu-24.04"));
    assert!(block.contains("python-version: [\"3.9\", \"3.13\"]"));
    assert!(block.contains("maturin develop --manifest-path bindings/Cargo.toml"));
    assert!(block.contains("python -m pytest tests/test_binding_smoke.py"));

    let job_head = "  binding-matrix:\n    strategy:";
    assert!(text.contains(job_head));
    assert!(!job_commands(&text, "binding-matrix").is_empty());
    for flag in ["false", "\"false\""] {
        let disabled = text.replace(
            job_head,
            &format!("  binding-matrix:\n    if: {flag}\n    strategy:"),
        );
        assert!(job_commands(&disabled, "binding-matrix").is_empty());
    }
}

#[test]
fn ci_carries_the_fleet_credential_hygiene() {
    let text = read(".github/workflows/ci.yml");
    // The workflow asks for no more than it uses. Its token
    // is limited to reading the repository, the checkout
    // leaves no credential behind for later steps, and the
    // toolchain action is pinned to a full commit SHA rather
    // than a moving branch name.
    assert!(text.contains("permissions:"));
    assert!(text.contains("contents: read"));
    // No permission line in the workflow carries a write
    // value on any scope, and no write-all shorthand stands:
    // a write grant beside the read grant, a job level
    // permissions block, or a further scope at write fails
    // this pin (WS-P74).
    assert!(!text.contains("write-all"));
    for line in text.lines() {
        let stripped = line.trim();
        assert!(
            !stripped.ends_with(": write"),
            "a permission line carries a write value: {stripped}"
        );
    }
    // Every checkout step stands judged in its own block, not
    // by one whole-text presence: the count was altered from 2
    // to 5 in WS-S1 as the mechanical consequence of adding the
    // cross-platform, msrv, and binding-matrix jobs beside test
    // and binding, with one checkout step per job, and dropping
    // the setting from any of the five or flipping any to true
    // fails this pin (WS-P73, WS-25).
    assert!(!text.contains("persist-credentials: true"));
    let checkout_blocks: Vec<&str> = text.split("- uses: actions/checkout@").skip(1).collect();
    assert_eq!(
        checkout_blocks.len(),
        5,
        "the workflow carries five checkout steps, one per job"
    );
    for block in checkout_blocks {
        let block = block.split("\n      - ").next().unwrap();
        assert!(
            block.contains("persist-credentials: false"),
            "a checkout step does not stand with persist-credentials: false"
        );
    }
    assert!(!text.contains("rust-toolchain@master"));
    // Every toolchain step stands judged across all five jobs,
    // not only the first one the file finds, and a shortened
    // pin on any fails this pin (WS-A12, WS-25).
    let toolchain_lines: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("dtolnay/rust-toolchain@"))
        .collect();
    assert_eq!(
        toolchain_lines.len(),
        5,
        "the workflow carries five pinned toolchain steps, one per job"
    );
    for toolchain_line in toolchain_lines {
        let pin = toolchain_line
            .split("dtolnay/rust-toolchain@")
            .nth(1)
            .unwrap()
            .trim();
        assert_eq!(pin.len(), 40, "{}", toolchain_line);
        assert!(pin
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
    }
}

#[test]
fn ci_runs_on_push_and_on_pull_request() {
    // The workflow's trigger block stands judged by this pin
    // alone: the gate pins read the jobs below it and never
    // consult the block, so deleting the pull_request entry
    // would pass every other pin while the hosted gate
    // stopped running on pull requests (WS-P75).
    let text = read(".github/workflows/ci.yml");
    let trigger_block = text
        .split("\npermissions:")
        .next()
        .expect("the workflow carries a permissions block");
    assert!(
        trigger_block.contains("push:"),
        "the workflow does not run on push"
    );
    assert!(
        trigger_block.contains("pull_request:"),
        "the workflow does not run on pull request"
    );
}

#[test]
fn ci_gate_parser_skips_a_step_disabled_with_if_false() {
    let ci_text = read(".github/workflows/ci.yml");
    let gate_step = "      - name: Run the tests\n        run: cargo test";
    assert!(ci_text.contains(gate_step));
    for flag in [
        "false",
        "\"false\"",
        "'false'",
        "False",
        "${{ false }}",
        "${{false}}",
        "${{ 'false' }}",
    ] {
        let disabled = ci_text.replace(
            gate_step,
            &format!("      - name: Run the tests\n        if: {flag}\n        run: cargo test"),
        );
        let commands = run_commands(&disabled);
        assert!(!commands.iter().any(|c| c == GATE_COMMAND));
        assert!(commands.iter().any(|c| c == SCAN_COMMAND));
    }
}

#[test]
fn ci_gate_parser_rejects_a_job_disabled_with_if_false() {
    let ci_text = read(".github/workflows/ci.yml");
    let job_head = "  test:\n    runs-on: ubuntu-latest";
    assert!(ci_text.contains(job_head));
    for flag in [
        "false",
        "\"false\"",
        "'false'",
        "False",
        "${{ false }}",
        "${{false}}",
        "${{ 'false' }}",
    ] {
        let disabled = ci_text.replace(
            job_head,
            &format!("  test:\n    if: {flag}\n    runs-on: ubuntu-latest"),
        );
        let commands = run_commands(&disabled);
        assert!(!commands.iter().any(|c| c == GATE_COMMAND));
        assert!(!commands.iter().any(|c| c == SCAN_COMMAND));
        assert!(!commands.iter().any(|c| c == FMT_COMMAND));
        assert!(!commands.iter().any(|c| c == CLIPPY_COMMAND));
    }
    let commands = run_commands(&ci_text);
    assert!(commands.iter().any(|c| c == GATE_COMMAND));
    assert!(commands.iter().any(|c| c == SCAN_COMMAND));
    assert!(commands.iter().any(|c| c == FMT_COMMAND));
    assert!(commands.iter().any(|c| c == CLIPPY_COMMAND));
}

fn binding_smoke_command_stands(ci_text: &str) -> bool {
    let Some(block) = ci_text.split("\n  binding:\n").nth(1) else {
        return false;
    };
    let mut job_disabled = false;
    let mut in_steps = false;
    let mut step_disabled = false;
    let mut step_carries_smoke = false;
    let mut smoke_stands = false;
    for line in block.lines() {
        let stripped = line.trim();
        if stripped.starts_with('#') {
            continue;
        }
        if line.starts_with("  ")
            && !line.starts_with("    ")
            && stripped.ends_with(':')
            && !stripped.contains(' ')
        {
            break;
        }
        if !in_steps && stripped.starts_with("if:") {
            if if_value_is_false(stripped) {
                job_disabled = true;
            }
            continue;
        }
        if stripped == "steps:" {
            in_steps = true;
            continue;
        }
        if in_steps && stripped.starts_with("- ") {
            if step_carries_smoke && !step_disabled {
                smoke_stands = true;
            }
            step_disabled = false;
            step_carries_smoke = false;
            let head = stripped[2..].trim();
            if if_value_is_false(head) {
                step_disabled = true;
            }
            if head == "python -m pytest tests/test_binding_smoke.py" {
                step_carries_smoke = true;
            }
            continue;
        }
        if in_steps {
            if if_value_is_false(stripped) {
                step_disabled = true;
            }
            if stripped == "python -m pytest tests/test_binding_smoke.py" {
                step_carries_smoke = true;
            }
        }
    }
    if step_carries_smoke && !step_disabled {
        smoke_stands = true;
    }
    smoke_stands && !job_disabled
}

#[test]
fn ci_carries_the_binding_job_undisabled_with_its_smoke_command() {
    let ci_text = read(".github/workflows/ci.yml");
    let job_head = "  binding:\n    runs-on: ubuntu-latest";
    assert!(ci_text.contains(job_head));
    assert!(binding_smoke_command_stands(&ci_text));
    for flag in [
        "false",
        "\"false\"",
        "'false'",
        "False",
        "${{ false }}",
        "${{false}}",
        "${{ 'false' }}",
    ] {
        let disabled = ci_text.replace(
            job_head,
            &format!("  binding:\n    if: {flag}\n    runs-on: ubuntu-latest"),
        );
        assert!(!binding_smoke_command_stands(&disabled));
    }
    let smoke_step = "      - name: Build the binding and run the smoke test\n        run: |";
    assert!(ci_text.contains(smoke_step));
    for flag in [
        "false",
        "\"false\"",
        "'false'",
        "False",
        "${{ false }}",
        "${{false}}",
        "${{ 'false' }}",
    ] {
        let disabled = ci_text.replace(
            smoke_step,
            &format!(
                "      - name: Build the binding and run the smoke test\n        if: {flag}\n        run: |"
            ),
        );
        assert!(!binding_smoke_command_stands(&disabled));
    }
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
    let result = scan_tree(&root());
    assert_eq!(result.status, 0, "{}", result.stdout);
    assert!(result.stdout.contains("em dash U+2014 count 0"));
    assert!(result.stdout.contains("en dash U+2013 count 0"));
}

const CANONICAL_ABOVE_MARKER_SHA256: &str =
    "bb3e2fc1790b13729da3495c3f0902b968577f4e45ceb27e48e90b489f36e1a7";

#[test]
fn agents_canonical_part_matches_pinned_digest() {
    let agents = std::fs::read(root().join("AGENTS.md")).unwrap();
    let marker: &[u8] = b"<!-- repo annex below this line -->";
    let position = agents
        .windows(marker.len())
        .position(|window| window == marker)
        .unwrap();
    let mut hasher = Sha256::new();
    hasher.update(&agents[..position]);
    let digest: String = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(digest, CANONICAL_ABOVE_MARKER_SHA256);
}

#[test]
fn readme_has_exactly_one_status_section() {
    let text = read("README.md");
    assert_eq!(text.matches("\n## Status\n").count(), 1);
}

#[test]
fn readme_carries_no_wrong_arc_label() {
    assert!(!read("README.md").contains("Fleet Operations"));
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
fn contract_obligations_carry_their_substance() {
    let text = read("CONTRACT.md");
    for phrase in [
        "present from the first commit",
        "every later change lands through a pull request",
        "no paid service",
        "cargo test plus the codepoint scan run through cargo",
        "0 of 100 until a full cycle",
        "no file carries a real trace or a real transcript or a real name",
        "SHA-256 digest of the part above the marked line",
        "Obligation WS-25 covers cross-platform path safety",
        "path_is_unsafe rejects any relative path carrying a colon character",
        "verify_checkpoint_strict in the library and wayside verify --strict",
        "StoreLock uses standard library File lock without fs2",
    ] {
        assert!(text.contains(phrase), "{phrase}");
    }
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
    // all is the pin; it reports the clean file only.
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
        if common::non_utf8_filename_unsupported(&err) {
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
// root; this pin stages it on a file entry, the seat a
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
        if common::non_utf8_filename_unsupported(&err) {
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
/// its counts as if the call had named one root only;
/// here the first root holds an em dash, so the standing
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
        .stdout(common::closed_pipe_stdio())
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
        .stdout(common::closed_pipe_stdio())
        .stderr(common::closed_pipe_stdio())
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
/// outside the root holding a dash file; a walk that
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
/// The link inside the root names a dash file outside it; a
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

// WS-S1: the release workflow's load-bearing seats stand
// pinned. release.yml carried no pins at all before this
// slice; the validator below names the seats a release
// depends on, and the test after it proves the validator
// discriminates by mutating each seat in turn. The seats
// are wayside's own, read from the workflow as it stands:
// the tag trigger and read-only top level, the verify
// job's version parity step and full gate, the four binary
// targets with their per-archive digests, the wheel and
// sdist builds through the bindings manifest, and the
// three publish jobs gated to tag pushes behind the
// verify and build jobs, with the crates.io token drawn
// from the OIDC auth action rather than a stored secret.

fn release_job_block<'a>(text: &'a str, job: &str) -> Option<&'a str> {
    let needle = format!("\n  {job}:\n");
    let start = text.find(&needle)? + needle.len();
    let rest = &text[start..];
    let mut end = rest.len();
    let mut offset = 0usize;
    for line in rest.split_inclusive('\n') {
        let stripped = line.trim();
        if offset > 0
            && line.starts_with("  ")
            && !line.starts_with("    ")
            && stripped.ends_with(':')
            && !stripped.contains(' ')
        {
            end = offset;
            break;
        }
        offset += line.len();
    }
    Some(&rest[..end])
}

fn release_workflow_holds(text: &str) -> Result<(), String> {
    let Some((header, _)) = text.split_once("\njobs:\n") else {
        return Err("missing jobs: section".to_string());
    };
    let header_lines: Vec<&str> = header
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    if !header_lines.contains(&"permissions:") || !header_lines.contains(&"contents: read") {
        return Err("missing top-level read-only contents permission".to_string());
    }
    for line in &header_lines {
        if line.contains(": write") || line.contains("write-all") {
            return Err(format!("elevated top-level permission line: {line}"));
        }
    }
    for req_trigger in ["tags:", "- \"v*\"", "workflow_dispatch:"] {
        if !header_lines.contains(&req_trigger) {
            return Err(format!("missing trigger element {req_trigger}"));
        }
    }

    let tag_gate = "if: github.event_name == 'push' && startsWith(github.ref, 'refs/tags/v')";
    let publish_needs = "needs: [verify, binaries, wheels, sdist]";

    let verify =
        release_job_block(text, "verify").ok_or_else(|| "missing verify job".to_string())?;
    for seat in [
        "Verify manifest version parity and tag match",
        "cargo test --locked",
        "cargo run --locked --bin codepoint_scan",
        "cargo fmt --check",
        "cargo clippy --locked --all-targets -- -D warnings",
        "cargo package --locked -p wayside",
        "maturin develop --locked --manifest-path bindings/Cargo.toml",
        "python -m pytest tests/test_binding_smoke.py",
    ] {
        if !verify.contains(seat) {
            return Err(format!("verify job missing seat: {seat}"));
        }
    }

    let binaries =
        release_job_block(text, "binaries").ok_or_else(|| "missing binaries job".to_string())?;
    if !binaries.contains("needs: verify") {
        return Err("binaries job not gated on verify".to_string());
    }
    for target in [
        "x86_64-unknown-linux-gnu",
        "aarch64-unknown-linux-gnu",
        "aarch64-apple-darwin",
        "x86_64-pc-windows-msvc",
    ] {
        if !binaries.contains(target) {
            return Err(format!("binaries matrix missing target {target}"));
        }
    }
    if !binaries.contains("cargo build --release --locked --bin wayside")
        || !binaries.contains(".sha256")
    {
        return Err("binaries job missing its build or digest seat".to_string());
    }

    let wheels =
        release_job_block(text, "wheels").ok_or_else(|| "missing wheels job".to_string())?;
    if !wheels.contains("needs: verify")
        || !wheels
            .contains("args: --release --locked --out dist --manifest-path bindings/Cargo.toml")
        || !wheels.contains("wayside/__init__.py")
    {
        return Err("wheels job missing its build or entry check seat".to_string());
    }

    let sdist = release_job_block(text, "sdist").ok_or_else(|| "missing sdist job".to_string())?;
    if !sdist.contains("needs: verify") || !sdist.contains("command: sdist") {
        return Err("sdist job missing its build seat".to_string());
    }

    let publish_crates = release_job_block(text, "publish-crates")
        .ok_or_else(|| "missing publish-crates job".to_string())?;
    for seat in [
        publish_needs,
        tag_gate,
        "environment: pypi",
        "id-token: write",
        "crates-io-auth-action@",
        "cargo publish --locked -p wayside",
    ] {
        if !publish_crates.contains(seat) {
            return Err(format!("publish-crates job missing seat: {seat}"));
        }
    }

    let publish_pypi = release_job_block(text, "publish-pypi")
        .ok_or_else(|| "missing publish-pypi job".to_string())?;
    for seat in [
        publish_needs,
        tag_gate,
        "environment: pypi",
        "id-token: write",
        "gh-action-pypi-publish@",
    ] {
        if !publish_pypi.contains(seat) {
            return Err(format!("publish-pypi job missing seat: {seat}"));
        }
    }

    let github_release = release_job_block(text, "github-release")
        .ok_or_else(|| "missing github-release job".to_string())?;
    for seat in [
        publish_needs,
        tag_gate,
        "contents: write",
        "action-gh-release@",
        "files: release-assets/*",
    ] {
        if !github_release.contains(seat) {
            return Err(format!("github-release job missing seat: {seat}"));
        }
    }

    if text.contains("secrets.") {
        return Err("the workflow reads a stored secret".to_string());
    }
    let checkout_blocks: Vec<&str> = text.split("- uses: actions/checkout@").skip(1).collect();
    if checkout_blocks.len() != 5 {
        return Err("the workflow does not carry five checkout steps".to_string());
    }
    for block in checkout_blocks {
        let block = block.split("\n      - ").next().unwrap();
        if !block.contains("persist-credentials: false") {
            return Err(
                "a checkout step does not stand with persist-credentials: false".to_string(),
            );
        }
    }
    let toolchain_lines: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("dtolnay/rust-toolchain@"))
        .collect();
    if toolchain_lines.len() != 5 {
        return Err("the workflow does not carry five toolchain steps".to_string());
    }
    for toolchain_line in toolchain_lines {
        let pin = toolchain_line
            .split("dtolnay/rust-toolchain@")
            .nth(1)
            .unwrap()
            .trim();
        if pin.len() != 40
            || !pin
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(format!(
                "toolchain step not pinned to a full SHA: {toolchain_line}"
            ));
        }
    }
    Ok(())
}

#[test]
fn release_workflow_carries_its_load_bearing_seats() {
    let text = read(".github/workflows/release.yml");
    if let Err(reason) = release_workflow_holds(&text) {
        panic!("release.yml failed the WS-S1 seat check, {reason}");
    }
    // Prove the validator discriminates against top-level
    // permission deletion or elevation, a dropped tag gate,
    // a dropped checkout hygiene seat, an unpinned toolchain,
    // a dropped binary target, a coupled release job graph,
    // and dropped verify seats.
    let no_top_perms = text.replacen("permissions:\n  contents: read\n", "", 1);
    assert!(release_workflow_holds(&no_top_perms).is_err());
    let write_top_perms = text.replacen(
        "permissions:\n  contents: read",
        "permissions:\n  contents: write",
        1,
    );
    assert!(release_workflow_holds(&write_top_perms).is_err());
    let ungated_pypi = text.replace(
        "  publish-pypi:\n    needs: [verify, binaries, wheels, sdist]\n    if: github.event_name == 'push' && startsWith(github.ref, 'refs/tags/v')",
        "  publish-pypi:\n    needs: [verify, binaries, wheels, sdist]",
    );
    assert!(release_workflow_holds(&ungated_pypi).is_err());
    let missing_persist = text.replacen("          persist-credentials: false\n", "", 1);
    assert!(release_workflow_holds(&missing_persist).is_err());
    let unpinned_rust = text.replacen(
        "dtolnay/rust-toolchain@683b588c487a69d01f6c6ddf40f036ff682cc2c8",
        "dtolnay/rust-toolchain@stable",
        1,
    );
    assert!(release_workflow_holds(&unpinned_rust).is_err());
    let dropped_windows = text.replace("x86_64-pc-windows-msvc", "removed-target");
    assert!(release_workflow_holds(&dropped_windows).is_err());
    let coupled_gh = text.replace(
        "  github-release:\n    needs: [verify, binaries, wheels, sdist]",
        "  github-release:\n    needs: [verify, binaries, wheels, sdist, publish-crates]",
    );
    assert!(release_workflow_holds(&coupled_gh).is_err());
    let no_package = text.replace("cargo package --locked -p wayside", "cargo package");
    assert!(release_workflow_holds(&no_package).is_err());
    let no_parity = text.replace(
        "Verify manifest version parity and tag match",
        "Verify versions",
    );
    assert!(release_workflow_holds(&no_parity).is_err());
}
