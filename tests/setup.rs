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
use std::path::PathBuf;

use sha2::{Digest, Sha256};

const MARKER: &str = "<!-- repo annex below this line -->";
const GATE_COMMAND: &str = "cargo test";
const SCAN_COMMAND: &str = "cargo run -p codepoint_scan";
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
        "Obligation WS-45 covers the packaging isolation and the public coordinates of the 1.0.0 release",
        "cargo install wayside installs the wayside binary alone",
        "no stored secret stands anywhere in the workflow text",
        "Obligation WS-46 covers the limits of this slice",
        "No checkpoint format byte changes",
        "The PyPI pending publisher registration stands outstanding outside this slice",
    ] {
        assert!(text.contains(phrase), "{phrase}");
    }
}

// WS-S1: the release workflow's load-bearing seats stand
// pinned. release.yml carried no pins at all before this
// slice. The validator below names the seats a release
// depends on, and the test after it proves the validator
// discriminates by mutating each seat in turn. The seats
// are wayside's own, read from the workflow as it stands:
// the tag trigger and read-only top level, the verify
// job's version parity step and full gate, the four binary
// targets with their per-archive digests, the wheel and
// sdist builds through the bindings manifest, and the
// publish jobs gated to tag pushes behind the verify and
// build jobs, with the crates.io token drawn from the OIDC
// auth action rather than a stored secret. WS-S5 grows the
// validator for the slice's seats: the dispatch tag input
// and concurrency header, the verify job's commit output
// and tag commit assertion, the tag ref checkouts with
// their verified-commit assertions in the five downstream
// jobs that check out, the maturin action pinned to a
// commit SHA, the sdist content verification, the
// publish-docker job logging in with the github.token
// context, skip-existing on the PyPI publish, and the
// consolidated SHA256SUMS.txt on the GitHub release.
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
    for req_header in [
        "concurrency:",
        "group: release-${{ inputs.tag || github.ref_name }}",
        "cancel-in-progress: false",
    ] {
        if !header_lines.contains(&req_header) {
            return Err(format!("missing header element {req_header}"));
        }
    }

    let tag_gate = "if: (github.event_name == 'push' && startsWith(github.ref, 'refs/tags/v')) || (github.event_name == 'workflow_dispatch' && inputs.tag != '')";
    let publish_needs = "needs: [verify, binaries, wheels, sdist]";

    let verify =
        release_job_block(text, "verify").ok_or_else(|| "missing verify job".to_string())?;
    for seat in [
        "Verify manifest version parity and tag match",
        "Assert the checked out commit is the tag commit",
        "Export the verified commit",
        "commit_sha: ${{ steps.verify_meta.outputs.commit_sha }}",
        "cargo test --locked",
        "cargo run --locked -p codepoint_scan",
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
        || !wheels.contains("wayside/__init__.pyi")
        || !wheels.contains("wayside/py.typed")
    {
        return Err("wheels job missing its build or entry check seat".to_string());
    }
    if text.matches("PyO3/maturin-action@").count() != 2
        || text
            .matches("PyO3/maturin-action@e83996d129638aa358a18fbd1dfb82f0b0fb5d3b")
            .count()
            != 2
    {
        return Err("a maturin action step is not pinned to the standing commit SHA".to_string());
    }

    let sdist = release_job_block(text, "sdist").ok_or_else(|| "missing sdist job".to_string())?;
    if !sdist.contains("needs: verify")
        || !sdist.contains("command: sdist")
        || !sdist.contains("Verify sdist entries")
    {
        return Err("sdist job missing its build or content check seat".to_string());
    }

    let publish_docker = release_job_block(text, "publish-docker")
        .ok_or_else(|| "missing publish-docker job".to_string())?;
    for seat in [
        "needs: verify",
        tag_gate,
        "packages: write",
        "password: ${{ github.token }}",
        "ghcr.io/david-engelmann/wayside",
        "Resolve container image tags",
        "docker/setup-qemu-action@c7c53464625b32c7a7e944ae62b3e17d2b600130",
        "docker/setup-buildx-action@8d2750c68a42422c14e847fe6c8ac0403b4cbd6f",
        "docker/login-action@c94ce9fb468520275223c153574b00df6fe4bcc9",
        "docker/build-push-action@10e90e3645eae34f1e60eeb005ba3a3d33f178e8",
        "platforms: linux/amd64,linux/arm64",
    ] {
        if !publish_docker.contains(seat) {
            return Err(format!("publish-docker job missing seat: {seat}"));
        }
    }
    if publish_docker.contains("docker/metadata-action") {
        return Err(
            "publish-docker job derives its image tags through the metadata action".to_string(),
        );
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
        "skip-existing: true",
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
        "SHA256SUMS.txt",
        "tag_name: ${{ inputs.tag || github.ref_name }}",
    ] {
        if !github_release.contains(seat) {
            return Err(format!("github-release job missing seat: {seat}"));
        }
    }

    if text.contains("secrets.") {
        return Err("the workflow reads a stored secret".to_string());
    }
    // The checkout count stands at six in WS-S5 as the named
    // mechanical consequence of the publish-docker job joining
    // the workflow beside verify, binaries, wheels, sdist, and
    // publish-crates, one checkout per job that builds or
    // publishes from the tree.
    let checkout_blocks: Vec<&str> = text.split("- uses: actions/checkout@").skip(1).collect();
    if checkout_blocks.len() != 6 {
        return Err("the workflow does not carry six checkout steps".to_string());
    }
    for block in &checkout_blocks {
        let block = block.split("\n      - ").next().unwrap();
        if !block
            .contains("ref: ${{ inputs.tag && format('refs/tags/{0}', inputs.tag) || github.ref }}")
        {
            return Err("a checkout step does not stand at the tag ref form".to_string());
        }
    }
    for block in checkout_blocks {
        let block = block.split("\n      - ").next().unwrap();
        if !block.contains("persist-credentials: false") {
            return Err(
                "a checkout step does not stand with persist-credentials: false".to_string(),
            );
        }
    }
    if text
        .matches("Assert checkout matches the verified commit")
        .count()
        != 5
        || text
            .matches("EXPECTED_SHA: ${{ needs.verify.outputs.commit_sha }}")
            .count()
            != 5
    {
        return Err(
            "a downstream job does not assert its checkout against the verified commit".to_string(),
        );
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
    // dropped verify seats, a dropped docker setup step, an
    // unpinned docker action, a metadata derived tag set, and
    // a renamed tag resolution step.
    let no_top_perms = text.replacen("permissions:\n  contents: read\n", "", 1);
    assert!(release_workflow_holds(&no_top_perms).is_err());
    let write_top_perms = text.replacen(
        "permissions:\n  contents: read",
        "permissions:\n  contents: write",
        1,
    );
    assert!(release_workflow_holds(&write_top_perms).is_err());
    let ungated_pypi = text.replace(
        "  publish-pypi:\n    needs: [verify, binaries, wheels, sdist]\n    if: (github.event_name == 'push' && startsWith(github.ref, 'refs/tags/v')) || (github.event_name == 'workflow_dispatch' && inputs.tag != '')",
        "  publish-pypi:\n    needs: [verify, binaries, wheels, sdist]",
    );
    assert!(release_workflow_holds(&ungated_pypi).is_err());
    let ungated_docker = text.replace(
        "  publish-docker:\n    needs: verify\n    if: (github.event_name == 'push' && startsWith(github.ref, 'refs/tags/v')) || (github.event_name == 'workflow_dispatch' && inputs.tag != '')",
        "  publish-docker:\n    needs: verify",
    );
    assert!(release_workflow_holds(&ungated_docker).is_err());
    let stored_secret_login = text.replace(
        "password: ${{ github.token }}",
        "password: ${{ secrets.GHCR_TOKEN }}",
    );
    assert!(release_workflow_holds(&stored_secret_login).is_err());
    let dropped_buildx = text.replace(
        "      - uses: docker/setup-buildx-action@8d2750c68a42422c14e847fe6c8ac0403b4cbd6f # v3\n",
        "",
    );
    assert!(release_workflow_holds(&dropped_buildx).is_err());
    let unpinned_login = text.replace(
        "docker/login-action@c94ce9fb468520275223c153574b00df6fe4bcc9",
        "docker/login-action@v3",
    );
    assert!(release_workflow_holds(&unpinned_login).is_err());
    let metadata_derived = text.replace(
        "docker/setup-qemu-action@c7c53464625b32c7a7e944ae62b3e17d2b600130",
        "docker/metadata-action@v5",
    );
    assert!(release_workflow_holds(&metadata_derived).is_err());
    let renamed_resolve = text.replace("Resolve container image tags", "Resolve tags");
    assert!(release_workflow_holds(&renamed_resolve).is_err());
    let no_skip_existing = text.replace("skip-existing: true", "skip-existing: false");
    assert!(release_workflow_holds(&no_skip_existing).is_err());
    let unpinned_maturin = text.replace(
        "PyO3/maturin-action@e83996d129638aa358a18fbd1dfb82f0b0fb5d3b",
        "PyO3/maturin-action@v1",
    );
    assert!(release_workflow_holds(&unpinned_maturin).is_err());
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

// WS-45: the four version seats stand at 1.0.0 in parity,
// the lockfile entries follow their manifests, and the
// bindings pyproject that carried the Python metadata
// before this slice stands absent.

fn manifest_version(text: &str, section: &str) -> String {
    let body = text
        .split(section)
        .nth(1)
        .unwrap_or_else(|| panic!("missing section {section}"));
    for line in body.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            break;
        }
        if let Some(rest) = line.strip_prefix("version = \"") {
            return rest.split('"').next().unwrap().to_string();
        }
    }
    panic!("missing version in section {section}");
}

fn lockfile_version(lock: &str, package: &str) -> String {
    let needle = format!("name = \"{package}\"\nversion = \"");
    let start = lock
        .find(&needle)
        .unwrap_or_else(|| panic!("missing lockfile entry for {package}"))
        + needle.len();
    lock[start..].split('"').next().unwrap().to_string()
}

#[test]
fn version_seats_stand_at_the_release_version_in_parity() {
    let cargo = manifest_version(&read("Cargo.toml"), "[package]");
    assert_eq!(cargo, "1.0.0");
    let bindings = manifest_version(&read("bindings/Cargo.toml"), "[package]");
    assert_eq!(bindings, cargo);
    let pyproject = manifest_version(&read("pyproject.toml"), "[project]");
    assert_eq!(pyproject, cargo);
    let init = read("python/wayside/__init__.py");
    let init_version = init
        .lines()
        .find_map(|line| line.trim().strip_prefix("__version__ = \""))
        .expect("__version__ stands in the package init")
        .split('"')
        .next()
        .unwrap();
    assert_eq!(init_version, cargo);
    let lock = read("Cargo.lock");
    assert_eq!(lockfile_version(&lock, "wayside"), cargo);
    assert_eq!(lockfile_version(&lock, "wayside-bindings"), cargo);
    assert!(
        !root().join("bindings/pyproject.toml").exists(),
        "the bindings pyproject stands removed, its metadata at the root pyproject"
    );
}

// WS-45: the workspace and package manifests carry the
// seats the obligation names, the root manifest declaring
// the wayside binary alone and the scanner and bindings
// manifests standing unpublished.

#[test]
fn workspace_and_package_manifests_carry_their_seats() {
    let cargo = read("Cargo.toml");
    assert!(cargo.contains("members = [\".\", \"crates/codepoint_scan\", \"bindings\"]"));
    assert!(cargo.contains("default-members = [\".\", \"crates/codepoint_scan\"]"));
    assert_eq!(
        cargo.matches("[[bin]]").count(),
        1,
        "the root declares one binary"
    );
    assert!(cargo.contains("name = \"wayside\"\npath = \"src/bin/wayside.rs\""));
    assert!(
        !cargo.contains("src/bin/codepoint_scan.rs"),
        "the root manifest declares no scanner binary seat"
    );
    assert!(cargo.contains("default-run = \"wayside\""));
    assert!(cargo.contains("readme = \"README.md\""));
    assert!(cargo.contains("repository = \"https://github.com/david-engelmann/wayside\""));
    assert!(cargo.contains("homepage = \"https://github.com/david-engelmann/wayside\""));
    assert!(cargo.contains("documentation = \"https://docs.rs/wayside\""));
    assert!(cargo.contains(
        "keywords = [\"checkpointing\", \"sessions\", \"agents\", \"snapshots\", \"backup\"]"
    ));
    assert!(cargo.contains(
        "categories = [\"command-line-utilities\", \"development-tools\", \"filesystem\"]"
    ));
    for excluded in [
        "\"AGENTS.md\"",
        "\"CONTRACT.md\"",
        "\"ROADMAP.md\"",
        "\"CHANGELOG.md\"",
        "\"Dockerfile\"",
        "\".dockerignore\"",
        "\"pyproject.toml\"",
        "\"bindings/**\"",
        "\"crates/**\"",
        "\"python/**\"",
        "\"tests/**\"",
        "\".github/**\"",
    ] {
        assert!(cargo.contains(excluded), "exclude list missing {excluded}");
    }
    assert!(cargo.contains("[profile.release]\nstrip = \"symbols\""));
    assert!(cargo.contains("[package.metadata.binstall]"));
    assert!(cargo.contains("wayside-v{ version }-{ target }{ archive-suffix }"));
    assert!(cargo.contains("[package.metadata.binstall.overrides.x86_64-pc-windows-msvc]"));
    assert!(cargo.contains("pkg-fmt = \"zip\""));

    let bindings = read("bindings/Cargo.toml");
    assert!(bindings.contains("publish = false"));
    assert!(bindings.contains("rust-version = \"1.89\""));
    assert!(bindings.contains("name = \"wayside\""));
    assert!(bindings.contains("crate-type = [\"cdylib\", \"rlib\"]"));

    let scanner = read("crates/codepoint_scan/Cargo.toml");
    assert!(scanner.contains("name = \"codepoint_scan\""));
    assert!(scanner.contains("publish = false"));
    assert!(scanner.contains("rust-version = \"1.89\""));

    let pyproject = read("pyproject.toml");
    assert!(pyproject.contains("name = \"wayside\""));
    assert!(pyproject.contains("manifest-path = \"bindings/Cargo.toml\""));
    assert!(pyproject.contains("module-name = \"wayside._wayside\""));
    assert!(pyproject.contains("python-source = \"python\""));
    assert!(pyproject.contains("features = [\"extension-module\"]"));
    assert!(pyproject.contains("path = \"LICENSE\""));
    assert!(pyproject.contains("format = [\"sdist\", \"wheel\"]"));

    let gitignore = read(".gitignore");
    for entry in [".mypy_cache/", ".pytest_cache/", ".venv-binding/"] {
        assert!(gitignore.contains(entry), ".gitignore missing {entry}");
    }
}

// WS-45: the PEP 561 marker stands empty and the stub
// declares the eight operations and the six exception
// classes and mirrors the runtime module's TypedDict
// shapes and export list.

#[test]
fn pep561_stub_declares_the_python_surface() {
    let marker = root().join("python/wayside/py.typed");
    assert!(marker.is_file(), "py.typed stands beside the package");
    assert_eq!(
        std::fs::read(&marker).unwrap().len(),
        0,
        "py.typed stands empty"
    );

    let stub = read("python/wayside/__init__.pyi");
    for op in [
        "checkpoint",
        "restore",
        "rewind",
        "fork",
        "list",
        "show",
        "verify",
        "compare",
    ] {
        assert!(
            stub.contains(&format!("def {op}(")),
            "stub missing operation {op}"
        );
    }
    for exc in [
        "WaysideError",
        "RefusalError",
        "InvalidNameError",
        "NotFoundError",
        "CorruptError",
        "TargetError",
    ] {
        assert!(
            stub.contains(&format!("class {exc}")),
            "stub missing exception {exc}"
        );
    }
    assert!(stub.contains("__version__: str"));

    let runtime = read("python/wayside/__init__.py");
    let shapes = [
        "ManifestDict",
        "CheckpointInfoDict",
        "ComparisonDict",
        "DatabaseDict",
        "DatabaseMemberDict",
        "FileEntryDict",
        "MemoryDict",
        "ForkedFromDict",
        "DatabaseStandingDict",
    ];
    for shape in shapes {
        assert!(
            runtime.contains(&format!("class {shape}")),
            "runtime module missing TypedDict {shape}"
        );
        assert!(
            stub.contains(&format!("class {shape}")),
            "stub missing TypedDict {shape}"
        );
    }
    let stub_all = stub
        .split("__all__ = [")
        .nth(1)
        .unwrap()
        .split(']')
        .next()
        .unwrap();
    let runtime_all = runtime
        .split("__all__ = [")
        .nth(1)
        .unwrap()
        .split(']')
        .next()
        .unwrap();
    assert_eq!(
        stub_all, runtime_all,
        "the stub export list mirrors the runtime one"
    );
}

// WS-45: the Dockerfile and its ignore file and the
// changelog carry the seats the obligation names.

#[test]
fn dockerfile_and_changelog_carry_their_seats() {
    let dockerfile = read("Dockerfile");
    for seat in [
        "FROM rust:1.91.1-bookworm AS builder",
        "FROM debian:bookworm-slim",
        "cargo build --release --locked --bin wayside",
        "strip target/release/wayside",
        "COPY --from=builder /build/target/release/wayside /usr/local/bin/wayside",
        "USER 65532:65532",
        "WORKDIR /work",
        "ENTRYPOINT [\"wayside\"]",
    ] {
        assert!(dockerfile.contains(seat), "Dockerfile missing seat: {seat}");
    }
    let useradd_line = dockerfile
        .lines()
        .find(|line| line.contains("useradd "))
        .expect("Dockerfile carries a useradd instruction");
    assert!(
        useradd_line.contains("--shell /usr/sbin/nologin"),
        "Dockerfile useradd instruction missing --shell /usr/sbin/nologin, {useradd_line}"
    );
    let dockerignore = read(".dockerignore");
    for entry in [
        "target",
        ".git",
        ".venv*",
        "dist",
        "build",
        "__pycache__",
        ".pytest_cache",
        ".mypy_cache",
        "*.egg-info",
        "release-staging",
        "release-assets",
    ] {
        assert!(
            dockerignore.lines().any(|line| line.trim() == entry),
            ".dockerignore missing entry {entry}"
        );
    }
    let changelog = read("CHANGELOG.md");
    assert!(changelog.starts_with("# Changelog\n"));
    assert!(changelog.contains("## 1.0.0"));
    assert!(changelog.contains("crates.io"));
    assert!(changelog.contains("PyPI"));
    assert!(changelog.contains("ghcr.io/david-engelmann/wayside"));
}

fn install_section(text: &str) -> Option<&str> {
    let start = text.find("\n## Install\n")? + "\n## Install\n".len();
    let rest = &text[start..];
    match rest.find("\n## ") {
        Some(end) => Some(&rest[..end]),
        None => Some(rest),
    }
}

fn fenced_command_lines(section: &str) -> Vec<&str> {
    let mut in_fence = false;
    let mut lines = Vec::new();
    for line in section.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence && !trimmed.is_empty() {
            lines.push(trimmed);
        }
    }
    lines
}

fn readme_install_routes_hold(text: &str) -> Result<(), String> {
    let section = install_section(text).ok_or_else(|| "missing ## Install section".to_string())?;
    let commands = fenced_command_lines(section);
    for exact_command in [
        "cargo install wayside",
        "cargo binstall wayside",
        "pip install wayside",
    ] {
        if !commands.contains(&exact_command) {
            return Err(format!(
                "README Install section missing fenced command {exact_command}"
            ));
        }
    }
    let has_docker_route = commands.iter().any(|line| {
        line.starts_with("docker run ")
            && line
                .split_whitespace()
                .any(|token| token == "ghcr.io/david-engelmann/wayside")
    });
    if !has_docker_route {
        return Err(
            "README Install section missing fenced docker run ghcr.io/david-engelmann/wayside command"
                .to_string(),
        );
    }
    Ok(())
}

// WS-P117 pins that the README Install section documents all
// four v1.0.0 install routes as complete fenced commands, and
// proves the validator fails when the section is absent, a
// route is suffixed or altered, a route is unfenced into
// prose, or a route is moved outside the Install section.
#[test]
fn readme_install_documents_all_four_release_routes() {
    let text = read("README.md");
    if let Err(reason) = readme_install_routes_hold(&text) {
        panic!("README.md failed the WS-P117 install route check, {reason}");
    }
    let no_section = text.replacen("\n## Install\n", "\n## Setup\n", 1);
    assert!(readme_install_routes_hold(&no_section).is_err());
    for (route, suffixed) in [
        ("cargo install wayside", "cargo install wayside-other"),
        ("cargo binstall wayside", "cargo binstall wayside-other"),
        ("pip install wayside", "pip install wayside-other"),
        (
            "ghcr.io/david-engelmann/wayside",
            "ghcr.io/david-engelmann/wayside-other",
        ),
    ] {
        let mutated = text.replace(route, suffixed);
        assert!(
            readme_install_routes_hold(&mutated).is_err(),
            "suffixed {route} must fail the install route pin"
        );
    }
    let unfenced = text.replacen(
        "```\ncargo install wayside\n```",
        "cargo install wayside",
        1,
    );
    assert!(
        readme_install_routes_hold(&unfenced).is_err(),
        "unfenced prose command must fail the install route pin"
    );
    let pip_block = "```\npip install wayside\n```";
    assert!(text.contains(pip_block));
    let moved_outside = format!("{}\n\n{pip_block}\n", text.replacen(pip_block, "", 1));
    assert!(
        readme_install_routes_hold(&moved_outside).is_err(),
        "moving a route outside ## Install must fail the install route pin"
    );
}
