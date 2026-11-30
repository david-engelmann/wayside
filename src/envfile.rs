//! The env file grammar of WS-26, one parser with two
//! callers: the file a caller names with --from-env-file and
//! the standing wayside.env a resume reads back.

use crate::errors::{Error, Result};
use crate::helpers::path_is_link_or_reparse;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// Read one env file from disk under the file discipline of
/// the memory document reader: a symbolic link is refused, a
/// path that is not a regular file is refused, and a read
/// failure is a clean error naming the path. The display name
/// is the name the error messages carry, which is the path as
/// the caller or the state directory gave it.
pub(crate) fn read_env_file(path: &Path, display: &str) -> Result<BTreeMap<String, String>> {
    if path_is_link_or_reparse(path) {
        return Err(Error::wayside(format!(
            "the env file at {display} is a symbolic link, \
             so it cannot be read as an env file"
        )));
    }
    if !path.is_file() {
        return Err(Error::wayside(format!(
            "the env file at {display} is not a regular file, \
             so it cannot be read as an env file"
        )));
    }
    let bytes = fs::read(path).map_err(|exc| {
        Error::wayside(format!("the env file at {display} cannot be read, {exc}"))
    })?;
    parse_env_text(&bytes, display)
}

/// Parse env file bytes into pairs under the grammar of
/// WS-26. A line whose first non-whitespace character is #
/// is a comment and is skipped, and an empty line and a
/// whitespace only line are skipped, and a line carrying no
/// equals sign is refused naming the file and the line, and a
/// repeated key takes its last value, and a value is
/// everything after the first equals sign, untrimmed. One
/// trailing carriage return is stripped from each line by the
/// line reader, one leading byte order mark is stripped from
/// the file, and a final line without a newline is read as a
/// line. Content that is not valid UTF-8 text is refused,
/// because env pairs are text.
pub(crate) fn parse_env_text(bytes: &[u8], display: &str) -> Result<BTreeMap<String, String>> {
    let body = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let text = std::str::from_utf8(body).map_err(|_| {
        Error::wayside(format!(
            "the env file at {display} is not valid UTF-8 text, \
             so it cannot be read as env pairs"
        ))
    })?;
    let mut pairs = BTreeMap::new();
    for (index, raw_line) in text.split('\n').enumerate() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        match line.split_once('=') {
            Some((key, value)) => {
                pairs.insert(key.to_string(), value.to_string());
            }
            None => {
                return Err(Error::wayside(format!(
                    "the env file at {display} carries no equals sign \
                     on line {}, so it cannot be read as env pairs",
                    index + 1
                )));
            }
        }
    }
    Ok(pairs)
}
