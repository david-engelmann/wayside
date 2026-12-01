//! Command line for wayside, a thin shell over the wayside
//! library.
//!
//! Every command names the store first. Errors the store
//! raises are printed as one line on stderr with the exit code
//! the error carries, and no traceback is ever printed for
//! them. Command output is written through a checked writer,
//! and a write that fails, a closed pipe or a full device, is
//! reported the same way, as one error line at exit 1, never
//! as a panic (WS-A26). The argument parser mirrors the Python argparse
//! surface of the Round 1 command line: the same usage texts,
//! the same parser error messages at exit 2, unambiguous
//! prefix abbreviations of long options, the equals form, and
//! parser extras reported by the top level parser.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use wayside::Error;

const MAIN_USAGE: &str = "usage: wayside [-h] [--version] --store STORE\n               {checkpoint,restore,rewind,fork,list,show,verify,compare,gc,prune,sessions,completions} ...";
const COMMANDS: [&str; 12] = [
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

const MAIN_HELP: &str = "usage: wayside [-h] [--version] --store STORE
               {checkpoint,restore,rewind,fork,list,show,verify,compare,gc,prune,sessions,completions} ...

Checkpoint the working state of an agent session so it can be resumed, forked,
or rewound after the process is gone.

positional arguments:
  {checkpoint,restore,rewind,fork,list,show,verify,compare,gc,prune,sessions,completions}
    checkpoint          record a new checkpoint of a session
    restore             materialize one checkpoint into a target directory
    rewind              restore a checkpoint earlier than the newest one
    fork                start a new session from a named checkpoint
    list                list the checkpoints of a session
    show                print the manifest of one checkpoint
    verify              verify one checkpoint against its recorded hashes
    compare             compare the recorded databases of two checkpoints
    gc                  collect the store's unreferenced blobs
    prune               delete counted checkpoints of a session
    sessions            list the sessions of the store
    completions         print a shell completion script

options:
  -h, --help            show this help message and exit
  --version             show program's version number and exit
  --store STORE         the store root directory, created by the first
                        checkpoint, falling back to the WAYSIDE_STORE
                        environment variable when the option is not named";

/// The bash completion script (WS-43), a constant beside
/// the help texts. The completions pin asserts that every
/// command word and every long option of the parser's tables
/// appears in this text.
const BASH_SCRIPT: &str = "# bash completion for wayside
_wayside() {
    local cur commands
    COMPREPLY=()
    cur=\"${COMP_WORDS[COMP_CWORD]}\"
    commands=\"checkpoint restore rewind fork list show verify compare gc prune sessions completions\"
    if [ \"$COMP_CWORD\" -eq 1 ]; then
        COMPREPLY=( $(compgen -W \"--store --help --version $commands\" -- \"$cur\") )
        return 0
    fi
    case \"${COMP_WORDS[1]}\" in
        checkpoint)
            COMPREPLY=( $(compgen -W \"--state --memory --env --database --from-env-file --ignore --note --lease-epoch --resume --v3 --json --help\" -- \"$cur\") )
            ;;
        restore|rewind)
            COMPREPLY=( $(compgen -W \"--target --preserve --env-out --memory-out --overwrite --json --help\" -- \"$cur\") )
            ;;
        fork|list|show)
            COMPREPLY=( $(compgen -W \"--json --help\" -- \"$cur\") )
            ;;
        verify)
            COMPREPLY=( $(compgen -W \"--strict --json --help\" -- \"$cur\") )
            ;;
        compare)
            COMPREPLY=( $(compgen -W \"--full --json --help\" -- \"$cur\") )
            ;;
        gc)
            COMPREPLY=( $(compgen -W \"--dry-run --json --help\" -- \"$cur\") )
            ;;
        prune)
            COMPREPLY=( $(compgen -W \"--sequence --keep-last --json --help\" -- \"$cur\") )
            ;;
        sessions)
            COMPREPLY=( $(compgen -W \"--json --help\" -- \"$cur\") )
            ;;
        completions)
            COMPREPLY=( $(compgen -W \"bash zsh --help\" -- \"$cur\") )
            ;;
    esac
}
complete -F _wayside wayside
";

/// The zsh completion script (WS-43), a constant beside the
/// help texts, carrying the same command words and long
/// options as the bash script.
const ZSH_SCRIPT: &str = "#compdef wayside
# zsh completion for wayside

_wayside() {
    local -a commands
    commands=(checkpoint restore rewind fork list show verify compare gc prune sessions completions)
    if (( CURRENT == 2 )); then
        _describe 'command' commands
        compadd -- --store --help --version
        return
    fi
    case \"$words[2]\" in
        checkpoint)
            compadd -- --state --memory --env --database --from-env-file --ignore --note --lease-epoch --resume --v3 --json --help
            ;;
        restore|rewind)
            compadd -- --target --preserve --env-out --memory-out --overwrite --json --help
            ;;
        fork|list|show)
            compadd -- --json --help
            ;;
        verify)
            compadd -- --strict --json --help
            ;;
        compare)
            compadd -- --full --json --help
            ;;
        gc)
            compadd -- --dry-run --json --help
            ;;
        prune)
            compadd -- --sequence --keep-last --json --help
            ;;
        sessions)
            compadd -- --json --help
            ;;
        completions)
            compadd -- bash zsh --help
            ;;
    esac
}

_wayside \"$@\"
";

fn sub_usage(command: &str) -> &'static str {
    match command {
        "checkpoint" => {
            "usage: wayside checkpoint [-h] --state STATE [--memory MEMORY]\n                          [--env KEY=VALUE] [--database PATH]\n                          [--from-env-file PATH] [--resume] [--v3]\n                          [--ignore PATH] [--note TEXT]\n                          [--lease-epoch EPOCH] [--json] session"
        }
        "restore" => {
            "usage: wayside restore [-h] --target TARGET [--overwrite]\n                       [--preserve PATH] [--env-out PATH]\n                       [--memory-out PATH] [--json] session sequence"
        }
        "rewind" => {
            "usage: wayside rewind [-h] --target TARGET [--overwrite]\n                      [--preserve PATH] [--env-out PATH]\n                      [--memory-out PATH] [--json] session sequence"
        }
        "fork" => "usage: wayside fork [-h] [--json] session sequence new_session",
        "list" => "usage: wayside list [-h] [--json] session",
        "verify" => "usage: wayside verify [-h] [--strict] [--json] session sequence",
        "compare" => "usage: wayside compare [-h] [--full] [--json] session first second",
        "gc" => "usage: wayside gc [-h] [--dry-run] [--json]",
        "prune" => "usage: wayside prune [-h] [--sequence SEQUENCE] [--keep-last N] [--json] session",
        "sessions" => "usage: wayside sessions [-h] [--json]",
        "completions" => "usage: wayside completions [-h] shell",
        _ => "usage: wayside show [-h] [--json] session sequence",
    }
}

fn sub_help(command: &str) -> String {
    let body = match command {
        "checkpoint" => {
            "positional arguments:\n  session\n\noptions:\n  -h, --help       show this help message and exit\n  --state STATE    the state directory to record\n  --memory MEMORY  a file holding the memory document to record, empty when\n                   omitted\n  --env KEY=VALUE  an env pair to declare, repeatable\n  --database PATH  declare a database bundle rooted at PATH inside the\n                   state directory, captured with its standing -wal and\n                   -journal companions, repeatable\n  --from-env-file PATH\n                   read env pairs from a file holding one pair per line,\n                   with comment lines and blank lines aside\n  --resume         ingest a standing wayside.env and wayside.memory in\n                   the state directory as the env pairs and the memory\n                   document\n  --v3             record the checkpoint as wayside-checkpoint/3 in the\n                   content-addressed blob store, as a store initialized\n                   for /3 already records every checkpoint\n  --ignore PATH    leave the entry at PATH and everything below it out\n                   of the checkpoint, composing with the state\n                   directory's .waysideignore, repeatable\n  --note TEXT      record a note of at most 512 characters in the\n                   checkpoint, recording it as /3\n  --lease-epoch EPOCH\n                   record a dibs lease epoch in the checkpoint,\n                   recording it as /3\n  --json           print the result as a JSON document"
        }
        "verify" => {
            "positional arguments:\n  session\n  sequence\n\noptions:\n  -h, --help   show this help message and exit\n  --strict     recompute and check every database bundle digest\n  --json       print the result as a JSON document"
        }
        "compare" => {
            "positional arguments:\n  session\n  first\n  second\n\n  Two targets may stand in place of the three positionals, each\n  a session and a sequence joined by a colon, to compare across\n  sessions.\n\noptions:\n  -h, --help   show this help message and exit\n  --full       also compare the recorded files and env and memory\n                   and directories of the two checkpoints\n  --json       print the result as a JSON document"
        }
        "restore" => {
            "positional arguments:\n  session\n  sequence\n\noptions:\n  -h, --help       show this help message and exit\n  --target TARGET  the target directory to write into\n  --overwrite      write into a populated target directory, exchanging\n                   entries under the two phase protocol of the contract\n  --preserve PATH  keep the target entry at PATH and everything below\n                   it untouched, repeatable\n  --env-out PATH   write the recorded env pairs to PATH instead of into\n                   the restored tree\n  --memory-out PATH\n                   write the recorded memory document to PATH instead\n                   of into the restored tree\n  --json           print the result as a JSON document"
        }
        "rewind" => {
            "positional arguments:\n  session\n  sequence\n\noptions:\n  -h, --help       show this help message and exit\n  --target TARGET  the target directory to write into\n  --overwrite      write into a populated target directory, exchanging\n                   entries under the two phase protocol of the contract\n  --preserve PATH  keep the target entry at PATH and everything below\n                   it untouched, repeatable\n  --env-out PATH   write the recorded env pairs to PATH instead of into\n                   the restored tree\n  --memory-out PATH\n                   write the recorded memory document to PATH instead\n                   of into the restored tree\n  --json           print the result as a JSON document"
        }
        "fork" => {
            "positional arguments:\n  session\n  sequence\n  new_session\n\noptions:\n  -h, --help   show this help message and exit\n  --json       print the result as a JSON document"
        }
        "list" => {
            "positional arguments:\n  session\n\noptions:\n  -h, --help   show this help message and exit\n  --json       print the result as a JSON document"
        }
        "gc" => {
            "options:\n  -h, --help   show this help message and exit\n  --dry-run    report what the sweep would collect and delete nothing\n  --json       print the result as a JSON document"
        }
        "prune" => {
            "positional arguments:\n  session\n\noptions:\n  -h, --help   show this help message and exit\n  --sequence SEQUENCE\n                   delete exactly the checkpoint of this sequence\n  --keep-last N\n                   keep the N newest counted checkpoints and delete\n                   every earlier counted one\n  --json       print the result as a JSON document"
        }
        "sessions" => {
            "options:\n  -h, --help   show this help message and exit\n  --json       print the result as a JSON document"
        }
        "completions" => {
            "positional arguments:\n  shell\n\noptions:\n  -h, --help   show this help message and exit"
        }
        _ => {
            "positional arguments:\n  session\n  sequence\n\noptions:\n  -h, --help   show this help message and exit\n  --json       print the result as a JSON document"
        }
    };
    format!("{}\n\n{body}", sub_usage(command))
}

struct ParserError {
    usage: &'static str,
    prog: String,
    message: String,
}

fn parser_error(usage: &'static str, prog: &str, message: String) -> ParserError {
    ParserError {
        usage,
        prog: prog.to_string(),
        message,
    }
}

impl ParserError {
    /// Report this failure the way dispatch reports every
    /// parser failure: the usage and the error line on
    /// standard error, at exit 2 (WS-A67).
    fn fail(&self) -> ExitCode {
        parser_fail(self.usage, &self.prog, &self.message)
    }
}

fn is_option_like(token: &str) -> bool {
    if token.len() < 2 || !token.starts_with('-') || token == "-" {
        return false;
    }
    // A token in the shape of a negative number is positional,
    // as argparse's negative number matcher holds when no
    // option looks like a negative number.
    let body = &token[1..];
    let mut parts = body.split('.');
    let head = parts.next().unwrap_or("");
    let digits_only = |part: &str| part.chars().all(|c| c.is_ascii_digit());
    let negative_number = match parts.next() {
        None => !head.is_empty() && digits_only(head),
        Some(tail) => {
            parts.next().is_none() && digits_only(head) && !tail.is_empty() && digits_only(tail)
        }
    };
    if negative_number {
        return false;
    }
    true
}

/// Resolve a long option token against the candidates of one
/// parser, the argparse way: an exact match wins, an
/// unambiguous prefix matches, an ambiguous prefix is an
/// error, and no match means the token is an extra.
fn resolve_long<'a>(name: &'a str, candidates: &[&'a str]) -> Result<Option<&'a str>, String> {
    if candidates.contains(&name) {
        return Ok(Some(name));
    }
    let matches: Vec<&str> = candidates
        .iter()
        .filter(|candidate| candidate.starts_with(name))
        .cloned()
        .collect();
    match matches.len() {
        0 => Ok(None),
        1 => Ok(Some(matches[0])),
        _ => Err(format!(
            "ambiguous option: {name} could match {}",
            matches.join(", ")
        )),
    }
}

struct SubArgs {
    positionals: Vec<String>,
    options: Vec<(String, String)>,
    flags: Vec<String>,
    extras: Vec<String>,
}

impl SubArgs {
    fn has_flag(&self, name: &str) -> bool {
        self.flags.iter().any(|seen| seen == name)
    }
}

/// Parse one subcommand's arguments. Option values are drawn
/// from the following token unless it is option like, boolean
/// flags take no argument, and tokens the subcommand does not
/// consume are collected as extras for the top level parser to
/// report.
fn parse_sub(
    command: &str,
    tokens: &[String],
    value_options: &[&str],
    flag_options: &[&str],
    positional_count: usize,
) -> Result<SubArgs, ParserError> {
    let mut candidates: Vec<&str> = value_options.to_vec();
    candidates.extend_from_slice(flag_options);
    candidates.push("--help");
    let mut result = SubArgs {
        positionals: Vec::new(),
        options: Vec::new(),
        flags: Vec::new(),
        extras: Vec::new(),
    };
    let mut index = 0;
    let mut after_separator = false;
    while index < tokens.len() {
        let token = &tokens[index];
        if !after_separator && token == "--" {
            after_separator = true;
            index += 1;
            continue;
        }
        if !after_separator && (token == "-h" || token == "--help") {
            exit_after_print(&format!("{}\n", sub_help(command)));
        }
        if !after_separator && token.starts_with("--") && token.len() > 2 {
            let (name, inline_value) = match token.find('=') {
                Some(pos) => (&token[..pos], Some(token[pos + 1..].to_string())),
                None => (&token[..], None),
            };
            match resolve_long(name, &candidates) {
                Ok(Some("--help")) => {
                    // A help flag carrying an inline value is
                    // refused, as the reference parser refuses
                    // it: the flag takes no argument (WS-A63).
                    if let Some(value) = &inline_value {
                        return Err(parser_error(
                            sub_usage(command),
                            &format!("wayside {command}"),
                            format!(
                                "argument -h/--help: ignored explicit argument {}",
                                wayside::py_repr(value)
                            ),
                        ));
                    }
                    exit_after_print(&format!("{}\n", sub_help(command)));
                }
                Ok(Some(flag)) if flag_options.contains(&flag) => {
                    if let Some(value) = &inline_value {
                        return Err(parser_error(
                            sub_usage(command),
                            &format!("wayside {command}"),
                            format!(
                                "argument {flag}: ignored explicit argument {}",
                                wayside::py_repr(value)
                            ),
                        ));
                    }
                    result.flags.push(flag.to_string());
                    index += 1;
                    continue;
                }
                Ok(Some(option)) => {
                    if let Some(value) = inline_value {
                        result.options.push((option.to_string(), value));
                        index += 1;
                    } else if index + 1 < tokens.len() && !is_option_like(&tokens[index + 1]) {
                        result
                            .options
                            .push((option.to_string(), tokens[index + 1].clone()));
                        index += 2;
                    } else {
                        return Err(parser_error(
                            sub_usage(command),
                            &format!("wayside {command}"),
                            format!("argument {option}: expected one argument"),
                        ));
                    }
                    continue;
                }
                Ok(None) => {
                    result.extras.push(token.clone());
                    index += 1;
                    continue;
                }
                Err(message) => {
                    return Err(parser_error(
                        sub_usage(command),
                        &format!("wayside {command}"),
                        message,
                    ));
                }
            }
        }
        if !after_separator && is_option_like(token) {
            result.extras.push(token.clone());
            index += 1;
            continue;
        }
        if result.positionals.len() < positional_count {
            result.positionals.push(token.clone());
        } else {
            result.extras.push(token.clone());
        }
        index += 1;
    }
    Ok(result)
}

fn option_value<'a>(args: &'a SubArgs, name: &str) -> Option<&'a str> {
    args.options
        .iter()
        .rev()
        .find(|(seen, _)| seen == name)
        .map(|(_, value)| value.as_str())
}

fn require(
    command: &str,
    args: &SubArgs,
    positional_names: &[&str],
    required_options: &[&str],
) -> Result<(), ParserError> {
    let mut missing: Vec<String> = Vec::new();
    for (index, name) in positional_names.iter().enumerate() {
        if args.positionals.len() <= index {
            missing.push(name.to_string());
        }
    }
    for name in required_options {
        if option_value(args, name).is_none() {
            missing.push(name.to_string());
        }
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(parser_error(
            sub_usage(command),
            &format!("wayside {command}"),
            format!(
                "the following arguments are required: {}",
                missing.join(", ")
            ),
        ))
    }
}

/// Python's int conversion for the sequence argument: optional
/// surrounding whitespace, an optional sign, digits with
/// single underscores between them.
fn python_int(text: &str) -> Option<i64> {
    python_int_wide(text).and_then(|value| i64::try_from(value).ok())
}

/// Python's int conversion at full width, for the lease epoch
/// argument: the grammar of python_int without the narrowing,
/// the epoch being recorded at i128 width (WS-34).
fn python_int_wide(text: &str) -> Option<i128> {
    let trimmed = text.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c'));
    let (sign, body) = if let Some(rest) = trimmed.strip_prefix('-') {
        (-1i128, rest)
    } else if let Some(rest) = trimmed.strip_prefix('+') {
        (1i128, rest)
    } else {
        (1i128, trimmed)
    };
    if body.is_empty() {
        return None;
    }
    let mut value: i128 = 0;
    let mut previous_digit = false;
    let mut previous_underscore = false;
    let mut seen_digit = false;
    for ch in body.chars() {
        if ch == '_' {
            if !previous_digit || previous_underscore {
                return None;
            }
            previous_underscore = true;
            previous_digit = false;
        } else if ch.is_ascii_digit() {
            value = value
                .checked_mul(10)?
                .checked_add(ch as i128 - '0' as i128)?;
            previous_digit = true;
            previous_underscore = false;
            seen_digit = true;
        } else {
            return None;
        }
    }
    if previous_underscore || !seen_digit {
        return None;
    }
    Some(sign * value)
}

fn sequence_arg(text: &str) -> Result<i64, Error> {
    python_int(text).ok_or_else(|| {
        Error::InvalidName(format!(
            "invalid sequence {}, use a positive integer",
            wayside::py_repr(text)
        ))
    })
}

fn keep_last_arg(text: &str) -> Result<u64, Error> {
    match python_int(text) {
        Some(value) if value >= 0 => Ok(value as u64),
        _ => Err(Error::InvalidName(format!(
            "invalid keep-last {}, use a non-negative integer",
            wayside::py_repr(text)
        ))),
    }
}

/// One cross-session compare target (WS-41): a session and a
/// sequence joined by a colon, each part judged by its
/// standing grammar, both refusing in the InvalidName family.
fn colon_target(text: &str) -> Result<(String, i64), Error> {
    let (session, sequence) = text.split_once(':').ok_or_else(|| {
        Error::InvalidName(format!(
            "invalid compare target {}, use a session and a sequence joined by a colon",
            wayside::py_repr(text)
        ))
    })?;
    wayside::validate_session_id(session)?;
    Ok((session.to_string(), sequence_arg(sequence)?))
}

/// Render one standing line of a comparison: the section
/// prefix, the path or key, and the standing, with the
/// only-side forms naming the side's label.
fn standing_line(
    prefix: &str,
    name: &str,
    standing: &wayside::DatabaseStanding,
    first_label: &str,
    second_label: &str,
) -> String {
    match standing {
        wayside::DatabaseStanding::Equal => format!("{prefix}{name} equal\n"),
        wayside::DatabaseStanding::Different => format!("{prefix}{name} different\n"),
        wayside::DatabaseStanding::OnlyFirst => {
            format!("{prefix}{name} recorded on {first_label} only\n")
        }
        wayside::DatabaseStanding::OnlySecond => {
            format!("{prefix}{name} recorded on {second_label} only\n")
        }
    }
}

fn lease_epoch_arg(text: &str) -> Result<i128, Error> {
    python_int_wide(text).ok_or_else(|| {
        Error::InvalidName(format!(
            "invalid lease epoch {}, use an integer",
            wayside::py_repr(text)
        ))
    })
}

fn parse_env(pairs: &[String]) -> Result<BTreeMap<String, String>, Error> {
    let mut env = BTreeMap::new();
    for pair in pairs {
        match pair.split_once('=') {
            Some((key, value)) => {
                env.insert(key.to_string(), value.to_string());
            }
            None => {
                return Err(Error::Wayside(format!(
                    "invalid env pair {}, use KEY=VALUE",
                    wayside::py_repr(pair)
                )));
            }
        }
    }
    Ok(env)
}

/// Collect the restore options of WS-26 and WS-27 from one
/// subcommand's parsed arguments, in the parser's standing
/// forms: the flag read as a flag, the repeatable option
/// collected in order, and each single value option taking
/// its last occurrence.
fn restore_options(args: &SubArgs) -> wayside::RestoreOptions {
    wayside::RestoreOptions {
        overwrite: args.has_flag("--overwrite"),
        preserve: args
            .options
            .iter()
            .filter(|(name, _)| name == "--preserve")
            .map(|(_, value)| value.clone())
            .collect(),
        env_out: option_value(args, "--env-out").map(PathBuf::from),
        memory_out: option_value(args, "--memory-out").map(PathBuf::from),
    }
}

fn read_memory(path: Option<&str>) -> Result<Vec<u8>, Error> {
    let Some(path) = path else {
        return Ok(Vec::new());
    };
    let memory_path = Path::new(path);
    if wayside::path_is_link_or_reparse(memory_path) {
        return Err(Error::Wayside(format!(
            "the memory document at {path} is a symbolic link, \
             so it cannot be read as a memory document"
        )));
    }
    if !memory_path.is_file() {
        return Err(Error::Wayside(format!(
            "the memory document at {path} is not a regular file, \
             so it cannot be read as a memory document"
        )));
    }
    std::fs::read(memory_path).map_err(|exc| {
        Error::Wayside(format!(
            "the memory document at {path} cannot be read, {exc}"
        ))
    })
}

fn report_error(error: &Error) -> ExitCode {
    // The error line is written fallibly: when stderr itself
    // cannot be written there is no channel left to report
    // through, and the exit code still carries the failure
    // (WS-A26).
    let mut err_out = std::io::stderr();
    let _ = writeln!(err_out, "error: {}", error.message());
    ExitCode::from(error.exit_code() as u8)
}

/// Write one block of command output to standard output. A
/// failed write is a typed error at exit 1, reported the way a
/// store refusal is reported, so a closed pipe or a full
/// output device never ends a command whose work has already
/// succeeded in a panic (WS-A26).
fn print_output(text: &str) -> Result<(), Error> {
    let mut out = std::io::stdout().lock();
    out.write_all(text.as_bytes())
        .and_then(|()| out.flush())
        .map_err(|exc| Error::Wayside(format!("the command output cannot be written, {exc}")))
}

/// Print a help text and exit: exit 0 when the text is
/// written, and the error's own exit code with the error line
/// on stderr when it cannot be (WS-A26).
fn exit_after_print(text: &str) -> ! {
    match print_output(text) {
        Ok(()) => std::process::exit(0),
        Err(error) => {
            let mut err_out = std::io::stderr();
            let _ = writeln!(err_out, "error: {}", error.message());
            std::process::exit(error.exit_code());
        }
    }
}

fn run() -> ExitCode {
    let mut argv: Vec<String> = Vec::new();
    for (index, argument) in std::env::args_os().skip(1).enumerate() {
        match argument.into_string() {
            Ok(argument) => argv.push(argument),
            Err(_) => {
                return parser_fail(
                    MAIN_USAGE,
                    "wayside",
                    &format!("argument {} is not valid Unicode", index + 1),
                );
            }
        }
    }
    match dispatch(&argv) {
        Ok(code) => code,
        Err(error) => report_error(&error),
    }
}

fn dispatch(argv: &[String]) -> Result<ExitCode, Error> {
    // Parse the top level: the store option and the subcommand
    // word, with the remaining tokens handed to the subcommand.
    let mut store: Option<String> = None;
    let mut index = 0;
    let mut command: Option<String> = None;
    let mut rest: Vec<String> = Vec::new();
    let mut extras: Vec<String> = Vec::new();
    let mut after_separator = false;
    while index < argv.len() {
        let token = &argv[index];
        if !after_separator && token == "--" {
            after_separator = true;
            index += 1;
            continue;
        }
        if after_separator {
            command = Some(token.clone());
            rest = argv[index + 1..].to_vec();
            break;
        }
        if token == "-h" || token == "--help" {
            print_output(&format!("{MAIN_HELP}\n"))?;
            return Ok(ExitCode::from(0));
        }
        if token.starts_with("--") && token.len() > 2 {
            let (name, inline_value) = match token.find('=') {
                Some(pos) => (&token[..pos], Some(token[pos + 1..].to_string())),
                None => (&token[..], None),
            };
            match resolve_long(name, &["--store", "--help", "--version"]) {
                Ok(Some("--version")) => {
                    // The version flag takes no argument and
                    // needs neither the store nor a command
                    // (WS-42).
                    if let Some(value) = &inline_value {
                        return Ok(parser_fail(
                            MAIN_USAGE,
                            "wayside",
                            &format!(
                                "argument --version: ignored explicit argument {}",
                                wayside::py_repr(value)
                            ),
                        ));
                    }
                    print_output(&format!("wayside {}\n", env!("CARGO_PKG_VERSION")))?;
                    return Ok(ExitCode::from(0));
                }
                Ok(Some("--help")) => {
                    // A help flag carrying an inline value is
                    // refused, as the reference parser refuses
                    // it: the flag takes no argument (WS-A63).
                    if let Some(value) = &inline_value {
                        return Ok(parser_fail(
                            MAIN_USAGE,
                            "wayside",
                            &format!(
                                "argument -h/--help: ignored explicit argument {}",
                                wayside::py_repr(value)
                            ),
                        ));
                    }
                    print_output(&format!("{MAIN_HELP}\n"))?;
                    return Ok(ExitCode::from(0));
                }
                Ok(Some("--store")) => {
                    if let Some(value) = inline_value {
                        store = Some(value);
                        index += 1;
                    } else if index + 1 < argv.len() && !is_option_like(&argv[index + 1]) {
                        store = Some(argv[index + 1].clone());
                        index += 2;
                    } else {
                        return Ok(parser_fail(
                            MAIN_USAGE,
                            "wayside",
                            "argument --store: expected one argument",
                        ));
                    }
                    continue;
                }
                Ok(Some(_)) => unreachable!(),
                Ok(None) => {
                    extras.push(token.clone());
                    index += 1;
                    continue;
                }
                Err(message) => {
                    return Ok(parser_fail(MAIN_USAGE, "wayside", &message));
                }
            }
        }
        if is_option_like(token) {
            extras.push(token.clone());
            index += 1;
            continue;
        }
        command = Some(token.clone());
        rest = argv[index + 1..].to_vec();
        break;
    }
    // The store option falls back to the WAYSIDE_STORE
    // environment variable, an empty value counting as unset
    // (WS-42).
    let env_store: Option<String> = std::env::var("WAYSIDE_STORE")
        .ok()
        .filter(|value| !value.is_empty());
    let Some(command) = command else {
        let mut missing = Vec::new();
        if store.is_none() && env_store.is_none() {
            missing.push("--store");
        }
        missing.push("command");
        return Ok(parser_fail(
            MAIN_USAGE,
            "wayside",
            &format!(
                "the following arguments are required: {}",
                missing.join(", ")
            ),
        ));
    };
    if !COMMANDS.contains(&command.as_str()) {
        return Ok(parser_fail(
            MAIN_USAGE,
            "wayside",
            &format!(
                "argument command: invalid choice: {} (choose from 'checkpoint', 'restore', 'rewind', 'fork', 'list', 'show', 'verify', 'compare', 'gc', 'prune', 'sessions', 'completions')",
                wayside::py_repr(&command)
            ),
        ));
    }
    // Compare alone varies its arity (WS-41): three
    // positionals for the standing same-session form, or two
    // colon targets for the cross-session form. The form is
    // chosen by counting the positional-shaped tokens, the
    // subcommand carrying no value options of its own whose
    // values could be miscounted.
    let compare_colon = command == "compare" && {
        let mut count = 0usize;
        let mut after_separator = false;
        for token in &rest {
            if !after_separator && token == "--" {
                after_separator = true;
            } else if after_separator || !is_option_like(token) {
                count += 1;
            }
        }
        count == 2
    };
    let parsed = match command.as_str() {
        "checkpoint" => parse_sub(
            &command,
            &rest,
            &[
                "--state",
                "--memory",
                "--env",
                "--database",
                "--from-env-file",
                "--ignore",
                "--note",
                "--lease-epoch",
            ],
            &["--resume", "--v3", "--json"],
            1,
        ),
        "restore" | "rewind" => parse_sub(
            &command,
            &rest,
            &["--target", "--preserve", "--env-out", "--memory-out"],
            &["--overwrite", "--json"],
            2,
        ),
        "fork" => parse_sub(&command, &rest, &[], &["--json"], 3),
        "list" => parse_sub(&command, &rest, &[], &["--json"], 1),
        "verify" => parse_sub(&command, &rest, &[], &["--strict", "--json"], 2),
        "compare" => parse_sub(
            &command,
            &rest,
            &[],
            &["--full", "--json"],
            if compare_colon { 2 } else { 3 },
        ),
        "gc" => parse_sub(&command, &rest, &[], &["--dry-run", "--json"], 0),
        "prune" => parse_sub(&command, &rest, &["--sequence", "--keep-last"], &["--json"], 1),
        "sessions" => parse_sub(&command, &rest, &[], &["--json"], 0),
        "completions" => parse_sub(&command, &rest, &[], &[], 1),
        _ => parse_sub(&command, &rest, &[], &["--json"], 2),
    };
    let args = match parsed {
        Ok(args) => args,
        Err(failure) => return Ok(failure.fail()),
    };
    let required = match command.as_str() {
        "checkpoint" => require(&command, &args, &["session"], &["--state"]),
        "restore" | "rewind" => require(&command, &args, &["session", "sequence"], &["--target"]),
        "fork" => require(
            &command,
            &args,
            &["session", "sequence", "new_session"],
            &[],
        ),
        "list" => require(&command, &args, &["session"], &[]),
        "compare" => {
            if compare_colon {
                require(&command, &args, &["first", "second"], &[])
            } else {
                require(&command, &args, &["session", "first", "second"], &[])
            }
        }
        "gc" => require(&command, &args, &[], &[]),
        "prune" => require(&command, &args, &["session"], &[]),
        "sessions" => require(&command, &args, &[], &[]),
        "completions" => require(&command, &args, &["shell"], &[]),
        _ => require(&command, &args, &["session", "sequence"], &[]),
    };
    if let Err(failure) = required {
        return Ok(failure.fail());
    }
    if command == "prune" {
        // The two selection forms are mutually exclusive and
        // one of them is required, refused at the parser in
        // the standing forms (WS-39).
        let has_sequence = option_value(&args, "--sequence").is_some();
        let has_keep_last = option_value(&args, "--keep-last").is_some();
        if has_sequence && has_keep_last {
            let later = args
                .options
                .iter()
                .rev()
                .find(|(name, _)| name == "--sequence" || name == "--keep-last")
                .map(|(name, _)| name.clone())
                .unwrap_or_default();
            let earlier = if later == "--sequence" {
                "--keep-last"
            } else {
                "--sequence"
            };
            return Ok(parser_error(
                sub_usage(&command),
                "wayside prune",
                format!("argument {later}: not allowed with argument {earlier}"),
            )
            .fail());
        }
        if !has_sequence && !has_keep_last {
            return Ok(parser_error(
                sub_usage(&command),
                "wayside prune",
                "one of the arguments --sequence --keep-last is required".to_string(),
            )
            .fail());
        }
    }
    if command == "completions" {
        // Completions takes no store and runs without one
        // (WS-43), so it answers here, ahead of the store
        // resolution, with its extras reported the way the
        // top level reports them.
        let mut all_extras = extras.clone();
        all_extras.extend(args.extras.iter().cloned());
        if !all_extras.is_empty() {
            return Ok(parser_fail(
                MAIN_USAGE,
                "wayside",
                &format!("unrecognized arguments: {}", all_extras.join(" ")),
            ));
        }
        return match args.positionals[0].as_str() {
            "bash" => {
                print_output(BASH_SCRIPT)?;
                Ok(ExitCode::from(0))
            }
            "zsh" => {
                print_output(ZSH_SCRIPT)?;
                Ok(ExitCode::from(0))
            }
            other => Ok(parser_fail(
                sub_usage(&command),
                "wayside completions",
                &format!(
                    "argument shell: invalid choice: {} (choose from 'bash', 'zsh')",
                    wayside::py_repr(other)
                ),
            )),
        };
    }
    let store = match store.or(env_store) {
        Some(store) => PathBuf::from(store),
        None => {
            return Ok(parser_fail(
                MAIN_USAGE,
                "wayside",
                "the following arguments are required: --store or WAYSIDE_STORE",
            ));
        }
    };
    extras.extend(args.extras.iter().cloned());
    if !extras.is_empty() {
        return Ok(parser_fail(
            MAIN_USAGE,
            "wayside",
            &format!("unrecognized arguments: {}", extras.join(" ")),
        ));
    }
    // A command with no positional, gc in this slice, leaves
    // the session empty; every command that reads it required
    // its positionals above.
    let session = args.positionals.first().cloned().unwrap_or_default();
    match command.as_str() {
        "checkpoint" => {
            let pairs: Vec<String> = args
                .options
                .iter()
                .filter(|(name, _)| name == "--env")
                .map(|(_, value)| value.clone())
                .collect();
            let env = parse_env(&pairs)?;
            let memory_arg = option_value(&args, "--memory");
            let memory = read_memory(memory_arg)?;
            let state = option_value(&args, "--state").unwrap();
            let databases: Vec<String> = args
                .options
                .iter()
                .filter(|(name, _)| name == "--database")
                .map(|(_, value)| value.clone())
                .collect();
            let sources = wayside::IngestSources {
                env_file: option_value(&args, "--from-env-file").map(Path::new),
                resume: args.has_flag("--resume"),
            };
            let options = wayside::CheckpointOptions {
                v3: args.has_flag("--v3"),
                ignore: args
                    .options
                    .iter()
                    .filter(|(name, _)| name == "--ignore")
                    .map(|(_, value)| value.clone())
                    .collect(),
                note: option_value(&args, "--note").map(str::to_string),
                lease_epoch: match option_value(&args, "--lease-epoch") {
                    Some(text) => Some(lease_epoch_arg(text)?),
                    None => None,
                },
            };
            let manifest = wayside::checkpoint_with_options(
                &store,
                &session,
                Path::new(state),
                Some(&env),
                memory_arg.map(|_| memory.as_slice()),
                &databases,
                sources,
                options,
            )?;
            if args.has_flag("--json") {
                print_output(&format!(
                    "{}\n",
                    wayside::render_checkpoint_json(&manifest.session, manifest.sequence)
                ))?;
            } else {
                print_output(&format!(
                    "session {} checkpoint {}\n",
                    manifest.session, manifest.sequence
                ))?;
            }
        }
        "restore" => {
            let sequence = sequence_arg(&args.positionals[1])?;
            let target = option_value(&args, "--target").unwrap();
            let options = restore_options(&args);
            wayside::restore_with_options(&store, &session, sequence, Path::new(target), &options)?;
            if args.has_flag("--json") {
                print_output(&format!(
                    "{}\n",
                    wayside::render_restore_json(&session, sequence, target)
                ))?;
            } else {
                print_output(&format!(
                    "restored session {session} checkpoint {sequence} to {target}\n"
                ))?;
            }
        }
        "rewind" => {
            let sequence = sequence_arg(&args.positionals[1])?;
            let target = option_value(&args, "--target").unwrap();
            let options = restore_options(&args);
            wayside::rewind_with_options(&store, &session, sequence, Path::new(target), &options)?;
            if args.has_flag("--json") {
                print_output(&format!(
                    "{}\n",
                    wayside::render_restore_json(&session, sequence, target)
                ))?;
            } else {
                print_output(&format!(
                    "rewound session {session} to checkpoint {sequence} at {target}\n"
                ))?;
            }
        }
        "fork" => {
            let sequence = sequence_arg(&args.positionals[1])?;
            let new_session = args.positionals[2].clone();
            let manifest = wayside::fork(&store, &session, sequence, &new_session)?;
            if args.has_flag("--json") {
                print_output(&format!(
                    "{}\n",
                    wayside::render_fork_json(
                        &session,
                        sequence,
                        &manifest.session,
                        manifest.sequence
                    )
                ))?;
            } else {
                print_output(&format!(
                    "forked session {session} checkpoint {sequence} to session {} checkpoint {}\n",
                    manifest.session, manifest.sequence
                ))?;
            }
        }
        "list" => {
            let entries = wayside::list_checkpoints(&store, &session)?;
            if args.has_flag("--json") {
                print_output(&format!("{}\n", wayside::render_list_json(&entries)))?;
            } else {
                let mut text = String::new();
                for entry in &entries {
                    text.push_str(&format!("{} {}\n", entry.sequence, entry.created_at));
                }
                print_output(&text)?;
            }
        }
        "verify" => {
            let sequence = sequence_arg(&args.positionals[1])?;
            if args.has_flag("--strict") {
                wayside::verify_checkpoint_strict(&store, &session, sequence)?;
            } else {
                wayside::verify_checkpoint(&store, &session, sequence)?;
            }
            if args.has_flag("--json") {
                print_output(&format!(
                    "{}\n",
                    wayside::render_verify_json(&session, sequence)
                ))?;
            } else {
                print_output(&format!(
                    "verified session {session} checkpoint {sequence}\n"
                ))?;
            }
        }
        "compare" => {
            let full = args.has_flag("--full");
            let (comparison, first_label, second_label) = if compare_colon {
                let (first_session, first) = colon_target(&args.positionals[0])?;
                let (second_session, second) = colon_target(&args.positionals[1])?;
                let comparison = wayside::compare_sessions(
                    &store,
                    &first_session,
                    first,
                    &second_session,
                    second,
                    full,
                )?;
                (
                    comparison,
                    format!("{first_session}:{first}"),
                    format!("{second_session}:{second}"),
                )
            } else {
                let first = sequence_arg(&args.positionals[1])?;
                let second = sequence_arg(&args.positionals[2])?;
                let comparison = if full {
                    wayside::compare_checkpoints_full(&store, &session, first, second)?
                } else {
                    wayside::compare_checkpoints(&store, &session, first, second)?
                };
                (
                    comparison,
                    format!("checkpoint {first}"),
                    format!("checkpoint {second}"),
                )
            };
            if args.has_flag("--json") {
                print_output(&format!(
                    "{}\n",
                    wayside::render_compare_json(&comparison)
                ))?;
                return Ok(ExitCode::from(0));
            }
            let mut text = String::new();
            if full {
                for entry in &comparison.files {
                    text.push_str(&standing_line(
                        "file ",
                        &entry.path,
                        &entry.standing,
                        &first_label,
                        &second_label,
                    ));
                }
            }
            for entry in &comparison.databases {
                text.push_str(&standing_line(
                    "",
                    &entry.path,
                    &entry.standing,
                    &first_label,
                    &second_label,
                ));
            }
            if full {
                for entry in &comparison.env {
                    text.push_str(&standing_line(
                        "env ",
                        &entry.key,
                        &entry.standing,
                        &first_label,
                        &second_label,
                    ));
                }
                if let Some(memory) = &comparison.memory {
                    match memory.standing {
                        wayside::DatabaseStanding::Equal => {
                            text.push_str("memory equal\n")
                        }
                        wayside::DatabaseStanding::Different => {
                            text.push_str("memory different\n")
                        }
                        _ => {}
                    }
                }
                for entry in &comparison.directories {
                    text.push_str(&standing_line(
                        "directory ",
                        &entry.path,
                        &entry.standing,
                        &first_label,
                        &second_label,
                    ));
                }
            }
            print_output(&text)?;
        }
        "sessions" => {
            let sessions = wayside::list_sessions(&store)?;
            if args.has_flag("--json") {
                print_output(&format!(
                    "{}\n",
                    wayside::render_sessions_json(&sessions)
                ))?;
            } else {
                let mut text = String::new();
                for info in &sessions {
                    match info.newest {
                        Some(newest) => {
                            text.push_str(&format!("{} {} {}\n", info.name, info.count, newest))
                        }
                        None => text.push_str(&format!("{} 0\n", info.name)),
                    }
                }
                print_output(&text)?;
            }
        }
        "prune" => {
            let selection = match (
                option_value(&args, "--sequence"),
                option_value(&args, "--keep-last"),
            ) {
                (Some(text), None) => {
                    wayside::PruneSelection::Sequence(sequence_arg(text)?)
                }
                (None, Some(text)) => wayside::PruneSelection::KeepLast(keep_last_arg(text)?),
                _ => unreachable!("the parser settled exactly one selection form"),
            };
            let report = wayside::prune(&store, &session, selection)?;
            if args.has_flag("--json") {
                print_output(&format!("{}\n", wayside::render_prune_json(&report)))?;
                return Ok(ExitCode::from(0));
            }
            let removed = if report.removed.is_empty() {
                "none".to_string()
            } else {
                report
                    .removed
                    .iter()
                    .map(|sequence| sequence.to_string())
                    .collect::<Vec<String>>()
                    .join(", ")
            };
            print_output(&format!(
                "pruned session {} checkpoints {}\n",
                report.session, removed
            ))?;
        }
        "gc" => {
            let report = wayside::gc(&store, args.has_flag("--dry-run"))?;
            if args.has_flag("--json") {
                print_output(&format!("{}\n", wayside::render_gc_json(&report)))?;
                return Ok(ExitCode::from(0));
            }
            let mut text = String::new();
            for path in &report.foreign {
                text.push_str(&format!("foreign {path} stands untouched\n"));
            }
            text.push_str(&format!(
                "gc examined {} blobs, kept {}, removed {} blobs and {} staging files, reclaimed {} bytes\n",
                report.examined,
                report.kept,
                report.removed,
                report.staging_removed,
                report.bytes_reclaimed
            ));
            print_output(&text)?;
        }
        _ => {
            let sequence = sequence_arg(&args.positionals[1])?;
            let manifest = wayside::show(&store, &session, sequence)?;
            print_output(&format!("{}\n", wayside::render_manifest(&manifest)))?;
        }
    }
    Ok(ExitCode::from(0))
}

fn parser_fail(usage: &str, prog: &str, message: &str) -> ExitCode {
    let mut err_out = std::io::stderr();
    let _ = writeln!(err_out, "{usage}");
    let _ = writeln!(err_out, "{prog}: error: {message}");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    run()
}
