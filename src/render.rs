//! The renderer, a manifest written out in its recorded byte form.

use crate::model::{
    CheckpointInfo, Comparison, DatabaseEntry, DatabaseStanding, GcReport, Manifest, PruneReport,
    SessionInfo,
};
use crate::{FORMAT_NAME, FORMAT_V2, FORMAT_V3};
use std::collections::BTreeMap;

/// Escape a string the way Python's json module escapes it with
/// its default ensure_ascii, so a manifest the port writes is
/// byte identical to the manifest the Python implementation
/// wrote for the same content: the quote, the backslash, and
/// every character outside the printable ASCII range is escaped,
/// with a surrogate pair for a character past the basic plane.
fn escape_json_string(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 || (c as u32) > 0x7e => {
                let n = c as u32;
                if n <= 0xffff {
                    out.push_str(&format!("\\u{n:04x}"));
                } else {
                    let shifted = n - 0x10000;
                    let high = 0xd800 + (shifted >> 10);
                    let low = 0xdc00 + (shifted & 0x3ff);
                    out.push_str(&format!("\\u{high:04x}\\u{low:04x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_indent(out: &mut String, level: usize) {
    for _ in 0..level {
        out.push_str("  ");
    }
}

fn render_env_object(env: &BTreeMap<String, String>, level: usize, out: &mut String) {
    if env.is_empty() {
        out.push_str("{}");
        return;
    }
    out.push_str("{\n");
    let count = env.len();
    for (index, (key, value)) in env.iter().enumerate() {
        write_indent(out, level + 1);
        escape_json_string(key, out);
        out.push_str(": ");
        escape_json_string(value, out);
        if index + 1 < count {
            out.push(',');
        }
        out.push('\n');
    }
    write_indent(out, level);
    out.push('}');
}

/// Render one recorded entries array, the files of a manifest
/// or the members of one database, whose entries all carry a
/// path, a hash, and a size in that key order (WS-A17), with
/// the conditional executable field of WS-32 standing first
/// in its sorted place when the entry carries the bit.
fn render_entries_array(entries: &[(&str, &str, i128, bool)], level: usize, out: &mut String) {
    if entries.is_empty() {
        out.push_str("[]");
        return;
    }
    out.push_str("[\n");
    let count = entries.len();
    for (index, entry) in entries.iter().enumerate() {
        write_indent(out, level + 1);
        out.push_str("{\n");
        if entry.3 {
            write_indent(out, level + 2);
            escape_json_string("executable", out);
            out.push_str(": ");
            out.push_str("true");
            out.push_str(",\n");
        }
        write_indent(out, level + 2);
        escape_json_string("path", out);
        out.push_str(": ");
        escape_json_string(entry.0, out);
        out.push_str(",\n");
        write_indent(out, level + 2);
        escape_json_string("sha256", out);
        out.push_str(": ");
        escape_json_string(entry.1, out);
        out.push_str(",\n");
        write_indent(out, level + 2);
        escape_json_string("size", out);
        out.push_str(": ");
        out.push_str(&entry.2.to_string());
        out.push('\n');
        write_indent(out, level + 1);
        out.push('}');
        if index + 1 < count {
            out.push(',');
        }
        out.push('\n');
    }
    write_indent(out, level);
    out.push(']');
}

fn render_databases_array(databases: &[DatabaseEntry], level: usize, out: &mut String) {
    if databases.is_empty() {
        out.push_str("[]");
        return;
    }
    out.push_str("[\n");
    let count = databases.len();
    for (index, entry) in databases.iter().enumerate() {
        write_indent(out, level + 1);
        out.push_str("{\n");
        write_indent(out, level + 2);
        escape_json_string("bundle_sha256", out);
        out.push_str(": ");
        escape_json_string(&entry.bundle_sha256, out);
        out.push_str(",\n");
        write_indent(out, level + 2);
        escape_json_string("members", out);
        out.push_str(": ");
        render_entries_array(
            &entry
                .members
                .iter()
                .map(|member| {
                    (
                        member.path.as_str(),
                        member.sha256.as_str(),
                        member.size,
                        member.executable,
                    )
                })
                .collect::<Vec<_>>(),
            level + 2,
            out,
        );
        out.push_str(",\n");
        write_indent(out, level + 2);
        escape_json_string("path", out);
        out.push_str(": ");
        escape_json_string(&entry.path, out);
        out.push('\n');
        write_indent(out, level + 1);
        out.push('}');
        if index + 1 < count {
            out.push(',');
        }
        out.push('\n');
    }
    write_indent(out, level);
    out.push(']');
}

fn render_directories_array(directories: &[String], level: usize, out: &mut String) {
    if directories.is_empty() {
        out.push_str("[]");
        return;
    }
    out.push_str("[\n");
    let count = directories.len();
    for (index, directory) in directories.iter().enumerate() {
        write_indent(out, level + 1);
        escape_json_string(directory, out);
        if index + 1 < count {
            out.push(',');
        }
        out.push('\n');
    }
    write_indent(out, level);
    out.push(']');
}

/// Render one manifest field (WS-A38): a fresh string
/// holding the field's indent, its escaped key, and the
/// colon separator, with the value rendered by the caller,
/// the shape every field of render_manifest shares.
fn render_field(key: &str, render: impl FnOnce(&mut String)) -> String {
    render_field_at(1, key, render)
}

fn render_field_at(level: usize, key: &str, render: impl FnOnce(&mut String)) -> String {
    let mut field = String::new();
    write_indent(&mut field, level);
    escape_json_string(key, &mut field);
    field.push_str(": ");
    render(&mut field);
    field
}

/// Join fields into one JSON object in the manifest
/// renderer's shape: sorted keys, two space indent, no
/// trailing newline (WS-42).
fn render_object(fields: Vec<String>) -> String {
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str(&fields.join(",\n"));
    out.push_str("\n}");
    out
}

fn render_string_array(values: &[String], level: usize, out: &mut String) {
    render_directories_array(values, level, out);
}

fn render_int_array(values: &[i64], level: usize, out: &mut String) {
    if values.is_empty() {
        out.push_str("[]");
        return;
    }
    out.push_str("[\n");
    let count = values.len();
    for (index, value) in values.iter().enumerate() {
        write_indent(out, level + 1);
        out.push_str(&value.to_string());
        if index + 1 < count {
            out.push(',');
        }
        out.push('\n');
    }
    write_indent(out, level);
    out.push(']');
}

/// The word a standing carries in a --json document (WS-42).
fn standing_word(standing: &DatabaseStanding) -> &'static str {
    match standing {
        DatabaseStanding::Equal => "equal",
        DatabaseStanding::Different => "different",
        DatabaseStanding::OnlyFirst => "only_first",
        DatabaseStanding::OnlySecond => "only_second",
    }
}

/// Render one standings array of a comparison document: one
/// object per entry carrying its name under `key_name` and
/// its standing as a word.
fn render_standings_array(
    entries: &[(&str, &DatabaseStanding)],
    key_name: &str,
    level: usize,
    out: &mut String,
) {
    if entries.is_empty() {
        out.push_str("[]");
        return;
    }
    out.push_str("[\n");
    let count = entries.len();
    for (index, (name, standing)) in entries.iter().enumerate() {
        write_indent(out, level + 1);
        out.push_str("{\n");
        let fields = vec![
            render_field_at(level + 2, key_name, |field| {
                escape_json_string(name, field);
            }),
            render_field_at(level + 2, "standing", |field| {
                escape_json_string(standing_word(standing), field);
            }),
        ];
        out.push_str(&fields.join(",\n"));
        out.push('\n');
        write_indent(out, level + 1);
        out.push('}');
        if index + 1 < count {
            out.push(',');
        }
        out.push('\n');
    }
    write_indent(out, level);
    out.push(']');
}

/// The --json document of a checkpoint result (WS-42): the
/// facts of the result line, the session and the sequence.
pub fn render_checkpoint_json(session: &str, sequence: i64) -> String {
    render_object(vec![
        render_field("sequence", |field| {
            field.push_str(&sequence.to_string());
        }),
        render_field("session", |field| {
            escape_json_string(session, field);
        }),
    ])
}

/// The --json document of a restore or rewind result
/// (WS-42): the session, the sequence, and the target.
pub fn render_restore_json(session: &str, sequence: i64, target: &str) -> String {
    render_object(vec![
        render_field("sequence", |field| {
            field.push_str(&sequence.to_string());
        }),
        render_field("session", |field| {
            escape_json_string(session, field);
        }),
        render_field("target", |field| {
            escape_json_string(target, field);
        }),
    ])
}

/// The --json document of a fork result (WS-42): the source
/// session and sequence and the new session and its assigned
/// sequence.
pub fn render_fork_json(
    session: &str,
    sequence: i64,
    new_session: &str,
    new_sequence: i64,
) -> String {
    render_object(vec![
        render_field("new_sequence", |field| {
            field.push_str(&new_sequence.to_string());
        }),
        render_field("new_session", |field| {
            escape_json_string(new_session, field);
        }),
        render_field("sequence", |field| {
            field.push_str(&sequence.to_string());
        }),
        render_field("session", |field| {
            escape_json_string(session, field);
        }),
    ])
}

/// The --json document of a verify result (WS-42).
pub fn render_verify_json(session: &str, sequence: i64) -> String {
    render_object(vec![
        render_field("sequence", |field| {
            field.push_str(&sequence.to_string());
        }),
        render_field("session", |field| {
            escape_json_string(session, field);
        }),
        render_field("verified", |field| {
            field.push_str("true");
        }),
    ])
}

/// The --json document of a list result (WS-42): an array of
/// the checkpoints, each carrying its sequence and its
/// creation time.
pub fn render_list_json(entries: &[CheckpointInfo]) -> String {
    if entries.is_empty() {
        return "[]".to_string();
    }
    let mut out = String::new();
    out.push_str("[\n");
    let count = entries.len();
    for (index, entry) in entries.iter().enumerate() {
        write_indent(&mut out, 1);
        out.push_str("{\n");
        let fields = vec![
            render_field_at(2, "created_at", |field| {
                escape_json_string(&entry.created_at, field);
            }),
            render_field_at(2, "sequence", |field| {
                field.push_str(&entry.sequence.to_string());
            }),
        ];
        out.push_str(&fields.join(",\n"));
        out.push('\n');
        write_indent(&mut out, 1);
        out.push('}');
        if index + 1 < count {
            out.push(',');
        }
        out.push('\n');
    }
    out.push(']');
    out
}

/// The --json document of a sessions result (WS-42): an
/// array of the sessions, each carrying its name, its
/// checkpoint count, and its newest counted sequence where
/// one stands.
pub fn render_sessions_json(sessions: &[SessionInfo]) -> String {
    if sessions.is_empty() {
        return "[]".to_string();
    }
    let mut out = String::new();
    out.push_str("[\n");
    let count = sessions.len();
    for (index, info) in sessions.iter().enumerate() {
        write_indent(&mut out, 1);
        out.push_str("{\n");
        let mut fields = vec![render_field_at(2, "checkpoints", |field| {
            field.push_str(&info.count.to_string());
        })];
        if let Some(newest) = info.newest {
            fields.push(render_field_at(2, "newest", |field| {
                field.push_str(&newest.to_string());
            }));
        }
        fields.push(render_field_at(2, "session", |field| {
            escape_json_string(&info.name, field);
        }));
        out.push_str(&fields.join(",\n"));
        out.push('\n');
        write_indent(&mut out, 1);
        out.push('}');
        if index + 1 < count {
            out.push(',');
        }
        out.push('\n');
    }
    out.push(']');
    out
}

/// The --json document of a gc result (WS-42): the five
/// counts of the summary line and the foreign paths.
pub fn render_gc_json(report: &GcReport) -> String {
    render_object(vec![
        render_field("bytes_reclaimed", |field| {
            field.push_str(&report.bytes_reclaimed.to_string());
        }),
        render_field("examined", |field| {
            field.push_str(&report.examined.to_string());
        }),
        render_field("foreign", |field| {
            render_string_array(&report.foreign, 1, field);
        }),
        render_field("kept", |field| {
            field.push_str(&report.kept.to_string());
        }),
        render_field("removed", |field| {
            field.push_str(&report.removed.to_string());
        }),
        render_field("staging_removed", |field| {
            field.push_str(&report.staging_removed.to_string());
        }),
    ])
}

/// The --json document of a prune result (WS-42): the
/// session and the sequences removed.
pub fn render_prune_json(report: &PruneReport) -> String {
    render_object(vec![
        render_field("removed", |field| {
            render_int_array(&report.removed, 1, field);
        }),
        render_field("session", |field| {
            escape_json_string(&report.session, field);
        }),
    ])
}

/// The --json document of a compare result (WS-42): both
/// sessions and both sequences and one array per reported
/// section, each entry carrying its path or key and its
/// standing as a word, with memory as one object carrying
/// its standing.
pub fn render_compare_json(comparison: &Comparison) -> String {
    let mut fields = Vec::new();
    fields.push(render_field("databases", |field| {
        render_standings_array(
            &comparison
                .databases
                .iter()
                .map(|entry| (entry.path.as_str(), &entry.standing))
                .collect::<Vec<_>>(),
            "path",
            1,
            field,
        );
    }));
    if comparison.memory.is_some() {
        fields.push(render_field("directories", |field| {
            render_standings_array(
                &comparison
                    .directories
                    .iter()
                    .map(|entry| (entry.path.as_str(), &entry.standing))
                    .collect::<Vec<_>>(),
                "path",
                1,
                field,
            );
        }));
        fields.push(render_field("env", |field| {
            render_standings_array(
                &comparison
                    .env
                    .iter()
                    .map(|entry| (entry.key.as_str(), &entry.standing))
                    .collect::<Vec<_>>(),
                "key",
                1,
                field,
            );
        }));
        fields.push(render_field("files", |field| {
            render_standings_array(
                &comparison
                    .files
                    .iter()
                    .map(|entry| (entry.path.as_str(), &entry.standing))
                    .collect::<Vec<_>>(),
                "path",
                1,
                field,
            );
        }));
    }
    fields.push(render_field("first", |field| {
        field.push_str(&comparison.first.to_string());
    }));
    if let Some(memory) = &comparison.memory {
        fields.push(render_field("memory", |field| {
            field.push_str("{\n");
            let inner = vec![render_field_at(2, "standing", |inner_field| {
                escape_json_string(standing_word(&memory.standing), inner_field);
            })];
            field.push_str(&inner.join(",\n"));
            field.push('\n');
            write_indent(field, 1);
            field.push('}');
        }));
    }
    fields.push(render_field("second", |field| {
        field.push_str(&comparison.second.to_string());
    }));
    fields.push(render_field("second_session", |field| {
        escape_json_string(&comparison.second_session, field);
    }));
    fields.push(render_field("session", |field| {
        escape_json_string(&comparison.session, field);
    }));
    render_object(fields)
}

/// The format a manifest's content names (WS-A72): /1 when
/// both conditional lists stand empty, /2 when either
/// stands. The derivation stands stated once here, where
/// new_manifest and render_manifest once each stated it
/// under WS-A14's discipline, so a change to the rule is
/// taken up at this one seat or not at all.
pub(crate) fn manifest_format(databases: &[DatabaseEntry], directories: &[String]) -> &'static str {
    if databases.is_empty() && directories.is_empty() {
        FORMAT_NAME
    } else {
        FORMAT_V2
    }
}

/// Render a manifest exactly as the Python implementation's
/// sorted, two space indented json rendering renders it, with
/// no trailing newline. The stored manifest file carries this
/// text plus one newline, and the show command prints this text
/// plus one newline, so the two are byte identical. A
/// wayside-checkpoint/2 manifest renders by its own format
/// value, with the databases field standing in the sorted key
/// order the rendering keeps, after created_at, and the
/// directories field after it when a directory is recorded. A
/// /2 value with both lists empty renders as the /1 rendering
/// of the same value, because WS-21 writes that content as /1
/// and the reader refuses a /2 rendering whose conditional
/// fields stand empty.
pub fn render_manifest(manifest: &Manifest) -> String {
    // The rendering is derived from the content throughout,
    // as new_manifest derives the format (WS-A14): the format
    // line names /2 exactly when a conditional field stands,
    // and each conditional field below stands exactly when
    // its list is non empty, so a hand built value renders
    // the content it carries under the format that content
    // names, and no field it carries is dropped.
    let effective_format = if manifest.format == FORMAT_V3 {
        FORMAT_V3
    } else {
        manifest_format(&manifest.databases, &manifest.directories)
    };
    let mut out = String::new();
    out.push_str("{\n");
    let mut fields: Vec<String> = Vec::new();
    fields.push(render_field("created_at", |field| {
        escape_json_string(&manifest.created_at, field);
    }));

    if !manifest.databases.is_empty() {
        fields.push(render_field("databases", |field| {
            render_databases_array(&manifest.databases, 1, field);
        }));
    }

    if !manifest.directories.is_empty() {
        fields.push(render_field("directories", |field| {
            render_directories_array(&manifest.directories, 1, field);
        }));
    }

    fields.push(render_field("env", |field| {
        render_env_object(&manifest.env, 1, field);
    }));

    fields.push(render_field("files", |field| {
        render_entries_array(
            &manifest
                .files
                .iter()
                .map(|entry| {
                    (
                        entry.path.as_str(),
                        entry.sha256.as_str(),
                        entry.size,
                        entry.executable,
                    )
                })
                .collect::<Vec<_>>(),
            1,
            field,
        );
    }));

    if let Some(fork) = &manifest.forked_from {
        fields.push(render_field("forked_from", |field| {
            field.push_str("{\n");
            write_indent(field, 2);
            escape_json_string("sequence", field);
            field.push_str(": ");
            field.push_str(&fork.sequence.to_string());
            field.push_str(",\n");
            write_indent(field, 2);
            escape_json_string("session", field);
            field.push_str(": ");
            escape_json_string(&fork.session, field);
            field.push('\n');
            write_indent(field, 1);
            field.push('}');
        }));
    }

    fields.push(render_field("format", |field| {
        escape_json_string(effective_format, field);
    }));

    if let Some(epoch) = manifest.lease_epoch {
        fields.push(render_field("lease_epoch", |field| {
            field.push_str(&epoch.to_string());
        }));
    }

    fields.push(render_field("memory", |field| {
        field.push_str("{\n");
        write_indent(field, 2);
        escape_json_string("sha256", field);
        field.push_str(": ");
        escape_json_string(&manifest.memory.sha256, field);
        field.push_str(",\n");
        write_indent(field, 2);
        escape_json_string("size", field);
        field.push_str(": ");
        field.push_str(&manifest.memory.size.to_string());
        field.push('\n');
        write_indent(field, 1);
        field.push('}');
    }));

    if let Some(note) = &manifest.note {
        fields.push(render_field("note", |field| {
            escape_json_string(note, field);
        }));
    }

    fields.push(render_field("sequence", |field| {
        field.push_str(&manifest.sequence.to_string());
    }));

    fields.push(render_field("session", |field| {
        escape_json_string(&manifest.session, field);
    }));

    out.push_str(&fields.join(",\n"));
    out.push_str("\n}");
    out
}
