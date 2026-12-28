//! Rustfmt argument handling and execution shared by the binary and embedders.

use anyhow::{Result, format_err};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Error as IoError, Read, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use getopts::{Matches, Options};
use thiserror::Error;

use crate::config::load_config_in;
use crate::{
    CliOptions, Color, Config, Edition, EmitMode, ErrorKind, FileLines, FileName, FormatReport,
    FormatReportFormatterBuilder, Input, Session, StyleEdition, Verbosity, Version, diagnostics,
    is_nightly_channel,
};

/// Rustfmt operations.
enum Operation {
    /// Format files and their child modules.
    Format {
        files: Vec<PathBuf>,
        minimal_config_path: Option<PathBuf>,
    },
    /// Print the help message.
    Help(HelpOp),
    /// Print version information
    Version,
    /// Output default config to a file, or stdout if None
    ConfigOutputDefault { path: Option<PathBuf> },
    /// Output current config (as if formatting to a file) to stdout
    ConfigOutputCurrent { path: Option<PathBuf> },
    /// No file specified, read from stdin
    Stdin { input: String },
}

/// Rustfmt operations errors.
#[derive(Error, Debug)]
enum OperationError {
    /// An unknown help topic was requested.
    #[error("Unknown help topic: `{0}`.")]
    UnknownHelpTopic(String),
    /// An io error during reading or writing.
    #[error("{0}")]
    IoError(IoError),
    /// Attempt to use --emit with a mode which is not currently
    /// supported with standard input.
    #[error("Emit mode {0} not supported with standard output.")]
    StdinBadEmit(EmitMode),
    #[error(transparent)]
    PrintConfig(PrintConfigError),
}

// Errors related to the '--print-config' option.
#[derive(Error, Debug)]
enum PrintConfigError {
    /// An unknown print-config option was requested.
    #[error("Unknown print-config option: `{0}`.")]
    UnknownOption(String),
    #[error("The `--print-config=minimal` option requires an output path to write to")]
    MinimalPathNoPath,
    /// Attempt to generate a minimal config from standard input.
    #[error("The `--print-config=minimal` option doesn't work with standard input.")]
    MinimalPathWithStdin,
}

impl From<IoError> for OperationError {
    fn from(e: IoError) -> OperationError {
        OperationError::IoError(e)
    }
}

/// Arguments to `--help`
enum HelpOp {
    None,
    Config,
    FileLines,
}

fn make_opts() -> Options {
    let mut opts = Options::new();

    opts.optflag(
        "",
        "check",
        "Run in 'check' mode. Exits with 0 if input is formatted correctly. Exits \
         with 1 and prints a diff if formatting is required.",
    );
    let is_nightly = is_nightly_channel!();
    let emit_opts = if is_nightly {
        "[files|stdout|coverage|checkstyle|json]"
    } else {
        "[files|stdout]"
    };
    opts.optopt("", "emit", "What data to emit and how", emit_opts);
    opts.optflag("", "backup", "Backup any modified files.");
    opts.optopt(
        "",
        "config-path",
        "Recursively searches the given path for the rustfmt.toml config file. If not \
         found reverts to the input file path",
        "[Path for the configuration file]",
    );
    opts.optopt(
        "",
        "edition",
        "Rust edition to use",
        "[2015|2018|2021|2024]",
    );
    opts.optopt(
        "",
        "color",
        "Use colored output (if supported)",
        "[always|never|auto]",
    );
    opts.optopt(
        "",
        "print-config",
        "Dumps a default or minimal config to PATH. A minimal config is the \
         subset of the current config file used for formatting the current program. \
         `current` writes to stdout current config as if formatting the file at PATH.",
        "[default|minimal|current] PATH",
    );
    opts.optflag(
        "l",
        "files-with-diff",
        "Prints the names of mismatched files that were formatted. Prints the names of \
         files that would be formatted when used with `--check` mode. ",
    );
    opts.optmulti(
        "",
        "config",
        "Set options from command line. These settings take priority over .rustfmt.toml",
        "[key1=val1,key2=val2...]",
    );

    // TODO: update this when style edition 2027 is stabilized.
    let style_edition_values = if is_nightly {
        "[2015|2018|2021|2024|2027]"
    } else {
        "[2015|2018|2021|2024]"
    };
    opts.optopt(
        "",
        "style-edition",
        "The edition of the Style Guide.",
        style_edition_values,
    );

    if is_nightly {
        opts.optflag(
            "",
            "unstable-features",
            "Enables unstable features. Only available on nightly channel.",
        );
        opts.optopt(
            "",
            "file-lines",
            "Format specified line ranges. Run with `--help=file-lines` for \
             more detail (unstable).",
            "JSON",
        );
        opts.optflag(
            "",
            "error-on-unformatted",
            "Error if unable to get comments or string literals within max_width, \
             or they are left with trailing whitespaces (unstable).",
        );
        opts.optflag(
            "",
            "skip-children",
            "Don't reformat child modules (unstable).",
        );
    }

    opts.optflag("v", "verbose", "Print verbose output");
    opts.optflag("q", "quiet", "Print less output");
    opts.optflag("V", "version", "Show version information");
    let help_topics = if is_nightly {
        "`config` or `file-lines`"
    } else {
        "`config`"
    };
    let mut help_topic_msg = "Show this message or help about a specific topic: ".to_owned();
    help_topic_msg.push_str(help_topics);

    opts.optflagopt("h", "help", &help_topic_msg, "=TOPIC");

    opts
}

/// I/O for one Rustfmt invocation.
pub struct DriverIo<'a> {
    /// Source for a standalone stdin invocation.
    pub stdin: &'a mut dyn Read,
    /// Diff and emitted output destination.
    pub stdout: &'a mut dyn Write,
    /// Diagnostic output destination.
    pub stderr: &'a mut dyn Write,
    /// Whether stdout supports color.
    pub stdout_color: bool,
    /// Whether stderr supports color.
    pub stderr_color: bool,
}

/// The operation selected by the Rustfmt arguments.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RunKind {
    /// Help, version, or configuration information.
    #[default]
    Information,
    /// Formatting or emission.
    Format,
    /// Check mode with no in-place writes.
    Check,
}

/// Outcome from an individual formatter input.
#[derive(Debug)]
pub struct FileResult {
    /// The root file or stdin.
    pub input: FileName,
    /// The formatter's report or the native processing error.
    pub outcome: std::result::Result<FormatReport, ErrorKind>,
}

/// Observations from one Rustfmt session.
#[derive(Debug, Default)]
pub struct RunReport {
    /// The operation selected by the arguments.
    pub kind: RunKind,
    /// Whether the emitter found a difference.
    pub has_diff: bool,
    /// Whether an opt-in check found an error.
    pub has_check_errors: bool,
    /// Whether the parser found an error.
    pub has_parsing_errors: bool,
    /// Whether the formatter encountered an operational error.
    pub has_operational_errors: bool,
    /// Reports for the inputs processed, in order.
    pub files: Vec<FileResult>,
}

impl RunReport {
    /// Whether this check requires changes or has opt-in check errors.
    pub fn check_failed(&self) -> bool {
        self.kind == RunKind::Check
            && (self.has_diff || self.has_check_errors)
            && self
                .files
                .iter()
                .any(|entry| entry.input != FileName::Stdin)
    }
}

/// A Rustfmt invocation that could not finish successfully.
#[derive(Debug, Error)]
#[error("Rustfmt invocation failed")]
pub struct RunFailure {
    /// Results collected before failure.
    pub report: Box<RunReport>,
    /// Argument, config, or other operation error.
    #[source]
    pub operation: Option<anyhow::Error>,
    /// Error writing the emitter's closing output.
    pub finalization: Option<io::Error>,
    /// Error flushing the payload.
    pub stdout_flush: Option<io::Error>,
    /// Error writing or flushing diagnostics.
    pub diagnostics: Option<io::Error>,
}

/// Execute the Rustfmt driver with explicit paths, options, and I/O.
///
/// # Errors
///
/// Returns native failures and available input reports if execution or I/O fails.
pub fn run(
    directory: &Path,
    args: &[String],
    files: Vec<PathBuf>,
    mut io: DriverIo<'_>,
) -> std::result::Result<RunReport, Box<RunFailure>> {
    let mut report = RunReport::default();
    let mut finalization = None;
    let (result, diagnostic_bytes) = diagnostics::capture(io.stdout_color, io.stderr_color, || {
        execute(
            directory,
            args,
            files,
            &mut io,
            &mut report,
            &mut finalization,
        )
    });
    let stdout_flush = io.stdout.flush().err();
    let diagnostics = io
        .stderr
        .write_all(&diagnostic_bytes)
        .and_then(|()| io.stderr.flush())
        .err();
    if result.is_err()
        || report.has_operational_errors
        || report.has_parsing_errors
        || finalization.is_some()
        || stdout_flush.is_some()
        || diagnostics.is_some()
    {
        Err(Box::new(RunFailure {
            report: Box::new(report),
            operation: result.err(),
            finalization,
            stdout_flush,
            diagnostics,
        }))
    } else {
        Ok(report)
    }
}

fn execute(
    directory: &Path,
    args: &[String],
    files: Vec<PathBuf>,
    io: &mut DriverIo<'_>,
    report: &mut RunReport,
    finalization: &mut Option<io::Error>,
) -> Result<()> {
    let opts = make_opts();
    let args = expand_arguments(directory, args)?;
    let matches = opts.parse(&args)?;
    let options = GetOptsOptions::from_matches_in(directory, &matches)?;

    match determine_operation(&matches, directory, files, io.stdin)? {
        Operation::Help(HelpOp::None) => print_usage(io.stdout, &opts)?,
        Operation::Help(HelpOp::Config) => {
            Config::write_docs(io.stdout, options.unstable_features)?
        }
        Operation::Help(HelpOp::FileLines) => print_help_file_lines(io.stdout)?,
        Operation::Version => print_version(io.stdout)?,
        Operation::ConfigOutputDefault { path } => {
            let toml = Config::default().all_options().to_toml()?;
            if let Some(path) = path {
                File::create(path)?.write_all(toml.as_bytes())?;
            } else {
                io.stdout.write_all(toml.as_bytes())?;
            }
        }
        Operation::ConfigOutputCurrent { path } => {
            let path =
                path.ok_or_else(|| format_err!("PATH required for `--print-config current`"))?;
            let path = path.canonicalize().unwrap_or(path);
            let (config, _) = load_config_in(directory, path.parent(), Some(options))?;
            let toml = config.all_options().to_toml()?;
            io.stdout.write_all(toml.as_bytes())?;
        }
        Operation::Stdin { input } => {
            report.kind = if options.check {
                RunKind::Check
            } else {
                RunKind::Format
            };
            format_string(directory, input, options, io.stdout, report, finalization)?;
        }
        Operation::Format {
            files,
            minimal_config_path,
        } => {
            report.kind = if options.check {
                RunKind::Check
            } else {
                RunKind::Format
            };
            format(
                directory,
                files,
                minimal_config_path,
                &options,
                io.stdout,
                report,
                finalization,
            )?;
        }
    }
    Ok(())
}

fn expand_arguments(directory: &Path, args: &[String]) -> Result<Vec<String>> {
    let mut expanded = Vec::new();
    for argument in args {
        if let Some(filename) = argument.strip_prefix('@') {
            let path = directory.join(filename);
            let contents =
                fs::read_to_string(&path).map_err(|source| ArgumentFileError { path, source })?;
            expanded.extend(contents.lines().map(str::to_owned));
        } else {
            expanded.push(argument.clone());
        }
    }
    Ok(expanded)
}

#[derive(Debug, Error)]
#[error("failed to load argument file: {path}: {source}")]
struct ArgumentFileError {
    path: PathBuf,
    source: io::Error,
}

fn format_string(
    directory: &Path,
    input: String,
    options: GetOptsOptions,
    mut output: &mut dyn Write,
    report: &mut RunReport,
    finalization: &mut Option<io::Error>,
) -> Result<()> {
    // try to read config from local directory
    let (mut config, _) = load_config_in(directory, Some(directory), Some(options.clone()))?;

    if options.check {
        config.set_cli().emit_mode(EmitMode::Diff);
    } else {
        match options.emit_mode {
            // Emit modes which work with standard input
            // None means default, which is Stdout.
            None => {
                config
                    .set()
                    .emit_mode(options.emit_mode.unwrap_or(EmitMode::Stdout));
            }
            Some(EmitMode::Stdout) | Some(EmitMode::Checkstyle) | Some(EmitMode::Json) => {
                config
                    .set_cli()
                    .emit_mode(options.emit_mode.unwrap_or(EmitMode::Stdout));
            }
            Some(emit_mode) => {
                return Err(OperationError::StdinBadEmit(emit_mode).into());
            }
        }
    }
    config.set().verbose(Verbosity::Quiet);

    // parse file_lines
    if options.file_lines.is_all() {
        config.set().file_lines(options.file_lines);
    } else {
        config.set_cli().file_lines(options.file_lines);
    }

    for f in config.file_lines().files() {
        match *f {
            FileName::Stdin => {}
            _ => diagnostics::warning!("Warning: Extra file listed in file_lines option '{f}'"),
        }
    }

    let mut session = Session::try_new(config, &mut output)?;
    format_and_emit_report(&mut session, Input::Text(input), report);
    summarize(&session, report);
    *finalization = session.finish().err();
    Ok(())
}

fn format(
    directory: &Path,
    files: Vec<PathBuf>,
    minimal_config_path: Option<PathBuf>,
    options: &GetOptsOptions,
    mut output: &mut dyn Write,
    report: &mut RunReport,
    finalization: &mut Option<io::Error>,
) -> Result<()> {
    options.verify_file_lines(&files);
    let (config, config_path) = load_config_in(directory, None, Some(options.clone()))?;

    if config.verbose() == Verbosity::Verbose {
        if let Some(path) = config_path.as_ref() {
            writeln!(output, "Using rustfmt config file {}", path.display())?;
        }
    }

    let mut session = Session::try_new(config, &mut output)?;
    let result = (|| {
        for file in files {
            if !file.exists() || file.is_dir() {
                let (kind, message) = if file.is_dir() {
                    (
                        io::ErrorKind::InvalidInput,
                        format!("`{}` is a directory", file.display()),
                    )
                } else {
                    (
                        io::ErrorKind::NotFound,
                        format!("file `{}` does not exist", file.display()),
                    )
                };
                diagnostics::warning!("Error: {message}");
                session.add_operational_error();
                report.files.push(FileResult {
                    input: FileName::Real(file),
                    outcome: Err(io::Error::new(kind, message).into()),
                });
                continue;
            }
            if config_path.is_none() {
                let (local_config, local_path) =
                    load_config_in(directory, file.parent(), Some(options.clone()))?;
                if local_config.verbose() == Verbosity::Verbose {
                    if let (Some(path), Some(out)) = (local_path, session.out.as_deref_mut()) {
                        writeln!(
                            out,
                            "Using rustfmt config file {} for {}",
                            path.display(),
                            file.display()
                        )?;
                    }
                }
                session.override_config(local_config, |session| {
                    format_and_emit_report(session, Input::File(file), report);
                });
            } else {
                format_and_emit_report(&mut session, Input::File(file), report);
            }
        }
        if let Some(path) = minimal_config_path {
            let toml = session.config.used_options().to_toml()?;
            File::create(path)?.write_all(toml.as_bytes())?;
        }
        Ok(())
    })();

    summarize(&session, report);
    *finalization = session.finish().err();
    result
}

fn format_and_emit_report<T: Write>(
    session: &mut Session<'_, T>,
    input: Input,
    run: &mut RunReport,
) {
    let name = input.file_name();
    let outcome = session.format(input);
    match &outcome {
        Ok(report) if report.has_warnings() => {
            diagnostics::warning!(
                "{}",
                FormatReportFormatterBuilder::new(report)
                    .enable_colors(
                        session.config.color().use_colored_tty() && diagnostics::stderr_color()
                    )
                    .build()
            );
        }
        Err(error) => {
            diagnostics::warning!("Error writing files: {error}");
            session.add_operational_error();
        }
        Ok(_) => {}
    }
    run.files.push(FileResult {
        input: name,
        outcome,
    });
}

fn summarize<T: Write>(session: &Session<'_, T>, run: &mut RunReport) {
    run.has_diff = session.has_diff();
    run.has_check_errors = session.has_check_errors();
    run.has_parsing_errors = session.has_parsing_errors();
    run.has_operational_errors = session.has_operational_errors();
}

fn print_usage(output: &mut dyn Write, opts: &Options) -> io::Result<()> {
    let usage = opts.usage("Format Rust code\n\nusage: rustfmt [options] <file>...");
    write!(output, "{usage}")?;
    writeln!(
        output,
        "    @path               Read newline separated options from the file at
                        `path`. Can be specified more than once."
    )
}

fn print_help_file_lines(output: &mut dyn Write) -> io::Result<()> {
    writeln!(
        output,
        "If you want to restrict reformatting to specific sets of lines, you can
use the `--file-lines` option. Its argument is a JSON array of objects
with `file` and `range` properties, where `file` is a file name, and
`range` is an array representing a range of lines like `[7,13]`. Ranges
are 1-based and inclusive of both end points. Specifying an empty array
will result in no files being formatted. For example,

```
rustfmt src/lib.rs src/foo.rs --file-lines '[
    {{\"file\":\"src/lib.rs\",\"range\":[7,13]}},
    {{\"file\":\"src/lib.rs\",\"range\":[21,29]}},
    {{\"file\":\"src/foo.rs\",\"range\":[10,11]}},
    {{\"file\":\"src/foo.rs\",\"range\":[15,15]}}]'
```

would format lines `7-13` and `21-29` of `src/lib.rs`, and lines `10-11`,
and `15` of `src/foo.rs`. No other files would be formatted, even if they
are included as out of line modules from `src/lib.rs`."
    )
}

fn print_version(output: &mut dyn Write) -> io::Result<()> {
    let version_number = option_env!("CARGO_PKG_VERSION").unwrap_or("unknown");
    let commit_info = include_str!(concat!(env!("OUT_DIR"), "/commit-info.txt"));

    if commit_info.is_empty() {
        writeln!(output, "rustfmt {version_number}")
    } else {
        writeln!(output, "rustfmt {version_number}-{commit_info}")
    }
}

fn determine_operation(
    matches: &Matches,
    directory: &Path,
    mut files: Vec<PathBuf>,
    stdin: &mut dyn Read,
) -> Result<Operation, OperationError> {
    if matches.opt_present("h") {
        let Some(topic) = matches.opt_str("h") else {
            return Ok(Operation::Help(HelpOp::None));
        };

        return match topic.as_str() {
            "config" => Ok(Operation::Help(HelpOp::Config)),
            "file-lines" if is_nightly_channel!() => Ok(Operation::Help(HelpOp::FileLines)),
            _ => Err(OperationError::UnknownHelpTopic(topic)),
        };
    }
    let mut free_matches = matches.free.iter();

    let minimal_config_path = match matches.opt_str("print-config") {
        None => None,
        Some(kind) => {
            let path = free_matches.next().map(|path| directory.join(path));
            match kind.as_str() {
                "default" => return Ok(Operation::ConfigOutputDefault { path }),
                "current" => return Ok(Operation::ConfigOutputCurrent { path }),
                "minimal" => Some(path.ok_or(OperationError::PrintConfig(
                    PrintConfigError::MinimalPathNoPath,
                ))?),
                _ => {
                    return Err(OperationError::PrintConfig(
                        PrintConfigError::UnknownOption(kind),
                    ));
                }
            }
        }
    };

    if matches.opt_present("version") {
        return Ok(Operation::Version);
    }

    files.extend(free_matches.map(|s| {
        let p = directory.join(s);
        // we will do comparison later, so here tries to canonicalize first
        // to get the expected behavior.
        p.canonicalize().unwrap_or(p)
    }));

    // if no file argument is supplied, read from stdin
    if files.is_empty() {
        if minimal_config_path.is_some() {
            return Err(OperationError::PrintConfig(
                PrintConfigError::MinimalPathWithStdin,
            ));
        }
        let mut buffer = String::new();
        stdin.read_to_string(&mut buffer)?;

        return Ok(Operation::Stdin { input: buffer });
    }

    Ok(Operation::Format {
        files,
        minimal_config_path,
    })
}

const STABLE_EMIT_MODES: [EmitMode; 3] = [EmitMode::Files, EmitMode::Stdout, EmitMode::Diff];

/// Parsed command line options.
#[derive(Clone, Debug, Default)]
struct GetOptsOptions {
    skip_children: Option<bool>,
    quiet: bool,
    verbose: bool,
    config_path: Option<PathBuf>,
    inline_config: HashMap<String, String>,
    emit_mode: Option<EmitMode>,
    backup: bool,
    check: bool,
    edition: Option<Edition>,
    style_edition: Option<StyleEdition>,
    color: Option<Color>,
    file_lines: FileLines, // Default is all lines in all files.
    unstable_features: bool,
    error_on_unformatted: Option<bool>,
    print_misformatted_file_names: bool,
}

impl GetOptsOptions {
    #[cfg(test)]
    fn from_matches(matches: &Matches) -> Result<GetOptsOptions> {
        Self::from_matches_in(Path::new("."), matches)
    }

    fn from_matches_in(directory: &Path, matches: &Matches) -> Result<GetOptsOptions> {
        let mut options = GetOptsOptions::default();
        options.verbose = matches.opt_present("verbose");
        options.quiet = matches.opt_present("quiet");
        if options.verbose && options.quiet {
            return Err(format_err!("Can't use both `--verbose` and `--quiet`"));
        }

        let rust_nightly = is_nightly_channel!();

        if rust_nightly {
            options.unstable_features = matches.opt_present("unstable-features");

            if options.unstable_features {
                if matches.opt_present("skip-children") {
                    options.skip_children = Some(true);
                }
                if matches.opt_present("error-on-unformatted") {
                    options.error_on_unformatted = Some(true);
                }
                if let Some(ref file_lines) = matches.opt_str("file-lines") {
                    options.file_lines = FileLines::parse_in(directory, file_lines)?;
                }
            } else {
                let mut unstable_options = vec![];
                if matches.opt_present("skip-children") {
                    unstable_options.push("`--skip-children`");
                }
                if matches.opt_present("error-on-unformatted") {
                    unstable_options.push("`--error-on-unformatted`");
                }
                if matches.opt_present("file-lines") {
                    unstable_options.push("`--file-lines`");
                }
                if !unstable_options.is_empty() {
                    let s = if unstable_options.len() == 1 { "" } else { "s" };
                    return Err(format_err!(
                        "Unstable option{} ({}) used without `--unstable-features`",
                        s,
                        unstable_options.join(", "),
                    ));
                }
            }
        }

        options.config_path = matches.opt_str("config-path").map(PathBuf::from);

        options.inline_config = matches
            .opt_strs("config")
            .iter()
            .flat_map(|config| config.split(','))
            .map(
                |key_val| match key_val.char_indices().find(|(_, ch)| *ch == '=') {
                    Some((middle, _)) => {
                        let (key, val) = (&key_val[..middle], &key_val[middle + 1..]);
                        if key != "file_lines" && !Config::is_valid_key_val(key, val) {
                            Err(format_err!("invalid key=val pair: `{}`", key_val))
                        } else {
                            Ok((key.to_string(), val.to_string()))
                        }
                    }

                    None => Err(format_err!(
                        "--config expects comma-separated list of key=val pairs, found `{}`",
                        key_val
                    )),
                },
            )
            .collect::<Result<HashMap<_, _>, _>>()?;

        if let Some(file_lines) = options.inline_config.remove("file_lines") {
            options.file_lines = FileLines::parse_in(directory, &file_lines)?;
        }

        options.check = matches.opt_present("check");
        if let Some(ref emit_str) = matches.opt_str("emit") {
            if options.check {
                return Err(format_err!("Invalid to use `--emit` and `--check`"));
            }

            options.emit_mode = Some(emit_mode_from_emit_str(emit_str)?);
        }

        if options.inline_config.contains_key("emit_mode") {
            if options.check {
                return Err(format_err!(
                    "Invalid to use `--config=emit_mode=<mode>` and `--check`"
                ));
            }
            if options.emit_mode.is_some() {
                return Err(format_err!(
                    "Invalid to use `--config=emit_mode=<mode>` and `--emit`"
                ));
            }
        }

        if let Some(ref edition_str) = matches.opt_str("edition") {
            options.edition = Some(edition_from_edition_str(edition_str)?);
        }

        if let Some(ref edition_str) = matches.opt_str("style-edition") {
            let style_edition = style_edition_from_style_edition_str(edition_str)?;
            options.style_edition = Some(style_edition);
        }

        if matches.opt_present("backup") {
            options.backup = true;
        }

        if matches.opt_present("files-with-diff") {
            options.print_misformatted_file_names = true;
        }

        if !rust_nightly {
            if let Some(ref emit_mode) = options.emit_mode {
                if !STABLE_EMIT_MODES.contains(emit_mode) {
                    return Err(format_err!(
                        "Invalid value for `--emit` - using an unstable \
                         value without `--unstable-features`",
                    ));
                }
            }
        }

        if let Some(ref color) = matches.opt_str("color") {
            match Color::from_str(color) {
                Ok(color) => options.color = Some(color),
                _ => return Err(format_err!("Invalid color: {}", color)),
            }
        }

        Ok(options)
    }

    fn verify_file_lines(&self, files: &[PathBuf]) {
        for f in self.file_lines.files() {
            match *f {
                FileName::Real(ref f) if files.contains(f) => {}
                FileName::Real(_) => {
                    diagnostics::warning!("Warning: Extra file listed in file_lines option '{f}'")
                }
                FileName::Stdin => diagnostics::warning!("Warning: Not a file '{f}'"),
            }
        }
    }
}

impl CliOptions for GetOptsOptions {
    fn apply_to(self, config: &mut Config) {
        if self.verbose {
            config.set_cli().verbose(Verbosity::Verbose);
        } else if self.quiet {
            config.set_cli().verbose(Verbosity::Quiet);
        } else {
            config.set().verbose(Verbosity::Normal);
        }

        if self.file_lines.is_all() {
            config.set().file_lines(self.file_lines);
        } else {
            config.set_cli().file_lines(self.file_lines);
        }

        if self.unstable_features {
            config.set_cli().unstable_features(self.unstable_features);
        } else {
            config.set().unstable_features(self.unstable_features);
        }
        if let Some(skip_children) = self.skip_children {
            config.set_cli().skip_children(skip_children);
        }
        if let Some(error_on_unformatted) = self.error_on_unformatted {
            config.set_cli().error_on_unformatted(error_on_unformatted);
        }
        if let Some(edition) = self.edition {
            config.set_cli().edition(edition);
        }
        if let Some(edition) = self.style_edition {
            config.set_cli().style_edition(edition);
        }
        if self.check {
            config.set_cli().emit_mode(EmitMode::Diff);
        } else if let Some(emit_mode) = self.emit_mode {
            config.set_cli().emit_mode(emit_mode);
        }
        if self.backup {
            config.set_cli().make_backup(true);
        }
        if let Some(color) = self.color {
            config.set_cli().color(color);
        }
        if self.print_misformatted_file_names {
            config.set_cli().print_misformatted_file_names(true);
        }

        for (key, val) in self.inline_config {
            config.override_value(&key, &val);
        }
    }

    fn config_path(&self) -> Option<&Path> {
        self.config_path.as_deref()
    }

    fn edition(&self) -> Option<Edition> {
        self.inline_config
            .get("edition")
            .map_or(self.edition, |e| Edition::from_str(e).ok())
    }

    fn style_edition(&self) -> Option<StyleEdition> {
        self.inline_config
            .get("style_edition")
            .map_or(self.style_edition, |se| StyleEdition::from_str(se).ok())
    }

    fn version(&self) -> Option<Version> {
        self.inline_config
            .get("version")
            .map(|version| Version::from_str(version).ok())
            .flatten()
    }
}

fn edition_from_edition_str(edition_str: &str) -> Result<Edition> {
    match edition_str {
        "2015" => Ok(Edition::Edition2015),
        "2018" => Ok(Edition::Edition2018),
        "2021" => Ok(Edition::Edition2021),
        "2024" => Ok(Edition::Edition2024),
        _ => Err(format_err!("Invalid value for `--edition`")),
    }
}

fn style_edition_from_style_edition_str(edition_str: &str) -> Result<StyleEdition> {
    match edition_str {
        "2015" => Ok(StyleEdition::Edition2015),
        "2018" => Ok(StyleEdition::Edition2018),
        "2021" => Ok(StyleEdition::Edition2021),
        "2024" => Ok(StyleEdition::Edition2024),
        "2027" => {
            if is_nightly_channel!() {
                Ok(StyleEdition::Edition2027)
            } else {
                Err(format_err!(
                    "`--style-edition=2027` is only available on the nightly channel"
                ))
            }
        }
        _ => Err(format_err!("Invalid value for `--style-edition`")),
    }
}

fn emit_mode_from_emit_str(emit_str: &str) -> Result<EmitMode> {
    match emit_str {
        "files" => Ok(EmitMode::Files),
        "stdout" => Ok(EmitMode::Stdout),
        "coverage" => Ok(EmitMode::Coverage),
        "checkstyle" => Ok(EmitMode::Checkstyle),
        "json" => Ok(EmitMode::Json),
        _ => Err(format_err!("Invalid value for `--emit`")),
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::load_config;
    use rustfmt_config_proc_macro::{nightly_only_test, stable_only_test};

    fn get_config<O: CliOptions>(path: Option<&Path>, options: Option<O>) -> Config {
        load_config(path, options).unwrap().0
    }

    #[test]
    fn flag_sets_style_edition_override_correctly() {
        let mut options = GetOptsOptions::default();
        options.style_edition = Some(StyleEdition::Edition2024);
        let config = get_config(None, Some(options));
        assert_eq!(config.style_edition(), StyleEdition::Edition2024);
    }

    #[test]
    fn edition_sets_style_edition_override_correctly() {
        let mut options = GetOptsOptions::default();
        options.edition = Some(Edition::Edition2024);
        let config = get_config(None, Some(options));
        assert_eq!(config.style_edition(), StyleEdition::Edition2024);
    }

    #[test]
    fn version_sets_style_edition_override_correctly() {
        let mut options = GetOptsOptions::default();
        options.inline_config = HashMap::from([("version".to_owned(), "Two".to_owned())]);
        let config = get_config(None, Some(options));
        assert_eq!(config.style_edition(), StyleEdition::Edition2024);
    }

    #[test]
    fn emit_mode_from_inline_config_is_rejected() {
        // Regression for #6999.
        let emit_modes = [
            "Files",
            "Stdout",
            "Coverage",
            "Checkstyle",
            "Json",
            "ModifiedLines",
            "Diff",
        ];
        for mode in emit_modes {
            let config = format!("emit_mode={mode}");

            let matches = make_opts().parse(["--check", "--config", &config]).unwrap();
            assert!(
                GetOptsOptions::from_matches(&matches).is_err(),
                "`--check` with `--config={config}` should be rejected"
            );

            let matches = make_opts()
                .parse(["--emit", "stdout", "--config", &config])
                .unwrap();
            assert!(
                GetOptsOptions::from_matches(&matches).is_err(),
                "`--emit` with `--config={config}` should be rejected"
            );
        }
    }

    #[test]
    fn version_config_file_sets_style_edition_override_correctly() {
        let options = GetOptsOptions::default();
        let config_file = Some(Path::new("tests/config/style-edition/just-version"));
        let config = get_config(config_file, Some(options));
        assert_eq!(config.style_edition(), StyleEdition::Edition2024);
    }

    #[test]
    fn style_edition_flag_has_correct_precedence_over_edition() {
        let mut options = GetOptsOptions::default();
        options.style_edition = Some(StyleEdition::Edition2021);
        options.edition = Some(Edition::Edition2024);
        let config = get_config(None, Some(options));
        assert_eq!(config.style_edition(), StyleEdition::Edition2021);
    }

    #[test]
    fn style_edition_flag_has_correct_precedence_over_version() {
        let mut options = GetOptsOptions::default();
        options.style_edition = Some(StyleEdition::Edition2018);
        options.inline_config = HashMap::from([("version".to_owned(), "Two".to_owned())]);
        let config = get_config(None, Some(options));
        assert_eq!(config.style_edition(), StyleEdition::Edition2018);
    }

    #[test]
    fn style_edition_flag_has_correct_precedence_over_edition_version() {
        let mut options = GetOptsOptions::default();
        options.style_edition = Some(StyleEdition::Edition2021);
        options.edition = Some(Edition::Edition2018);
        options.inline_config = HashMap::from([("version".to_owned(), "Two".to_owned())]);
        let config = get_config(None, Some(options));
        assert_eq!(config.style_edition(), StyleEdition::Edition2021);
    }

    #[test]
    fn style_edition_inline_has_correct_precedence_over_edition_version() {
        let mut options = GetOptsOptions::default();
        options.edition = Some(Edition::Edition2018);
        options.inline_config = HashMap::from([
            ("version".to_owned(), "One".to_owned()),
            ("style_edition".to_owned(), "2024".to_owned()),
        ]);
        let config = get_config(None, Some(options));
        assert_eq!(config.style_edition(), StyleEdition::Edition2024);
    }

    #[test]
    fn style_edition_config_file_trumps_edition_flag_version_inline() {
        let mut options = GetOptsOptions::default();
        let config_file = Some(Path::new("tests/config/style-edition/just-style-edition"));
        options.edition = Some(Edition::Edition2018);
        options.inline_config = HashMap::from([("version".to_owned(), "One".to_owned())]);
        let config = get_config(config_file, Some(options));
        assert_eq!(config.style_edition(), StyleEdition::Edition2024);
    }

    #[test]
    fn style_edition_config_file_trumps_edition_config_and_version_inline() {
        let mut options = GetOptsOptions::default();
        let config_file = Some(Path::new(
            "tests/config/style-edition/style-edition-and-edition",
        ));
        options.inline_config = HashMap::from([("version".to_owned(), "Two".to_owned())]);
        let config = get_config(config_file, Some(options));
        assert_eq!(config.style_edition(), StyleEdition::Edition2021);
        assert_eq!(config.edition(), Edition::Edition2024);
    }

    #[test]
    fn version_config_trumps_edition_config_and_flag() {
        let mut options = GetOptsOptions::default();
        let config_file = Some(Path::new("tests/config/style-edition/version-edition"));
        options.edition = Some(Edition::Edition2018);
        let config = get_config(config_file, Some(options));
        assert_eq!(config.style_edition(), StyleEdition::Edition2024);
    }

    #[test]
    fn style_edition_config_file_trumps_version_config() {
        let options = GetOptsOptions::default();
        let config_file = Some(Path::new(
            "tests/config/style-edition/version-style-edition",
        ));
        let config = get_config(config_file, Some(options));
        assert_eq!(config.style_edition(), StyleEdition::Edition2021);
    }

    #[test]
    fn style_edition_config_file_trumps_edition_version_config() {
        let options = GetOptsOptions::default();
        let config_file = Some(Path::new(
            "tests/config/style-edition/version-style-edition-and-edition",
        ));
        let config = get_config(config_file, Some(options));
        assert_eq!(config.style_edition(), StyleEdition::Edition2021);
    }

    #[test]
    fn correct_defaults_for_style_edition_loaded() {
        let mut options = GetOptsOptions::default();
        options.style_edition = Some(StyleEdition::Edition2024);
        let config = get_config(None, Some(options));
        assert_eq!(config.style_edition(), StyleEdition::Edition2024);
    }

    #[test]
    fn style_edition_defaults_overridden_from_config() {
        let options = GetOptsOptions::default();
        let config_file = Some(Path::new("tests/config/style-edition/overrides"));
        let config = get_config(config_file, Some(options));
        assert_eq!(config.style_edition(), StyleEdition::Edition2024);
        // FIXME: this test doesn't really exercise anything, since
        // `overflow_delimited_expr` is disabled by default in edition 2024.
        assert_eq!(config.overflow_delimited_expr(), false);
    }

    #[test]
    fn style_edition_defaults_overridden_from_cli() {
        let mut options = GetOptsOptions::default();
        let config_file = Some(Path::new("tests/config/style-edition/just-style-edition"));
        options.inline_config =
            HashMap::from([("overflow_delimited_expr".to_owned(), "true".to_owned())]);
        let config = get_config(config_file, Some(options));
        // FIXME: this test doesn't really exercise anything, since
        // `overflow_delimited_expr` is disabled by default in edition 2024.
        assert_eq!(config.overflow_delimited_expr(), true);
    }

    #[stable_only_test]
    #[test]
    fn unstable_style_edition_rejected_on_stable() {
        let matches = make_opts().parse(["--style-edition=2027"]).unwrap();
        assert!(
            GetOptsOptions::from_matches(&matches)
                .unwrap_err()
                .to_string()
                .contains("only available on the nightly channel")
        );
    }

    #[nightly_only_test]
    #[test]
    fn unstable_style_edition_allowed_on_nightly() {
        let matches = make_opts().parse(["--style-edition=2027"]).unwrap();
        assert_eq!(
            GetOptsOptions::from_matches(&matches)
                .unwrap()
                .style_edition,
            Some(StyleEdition::Edition2027)
        );
    }

    #[stable_only_test]
    #[test]
    fn stable_ignore_unstable_style_edition_fallback_to_stable_edition_defaults_opt_ed_2024() {
        let mut options = GetOptsOptions::default();
        // `unstable-style-edition` sets `style_edition=2027`.
        //
        // FIXME: implement a `style_edition=future` to have parity with `edition=future` so that we
        // have a perma-unstable option to use for this test.
        let config_file = Some(Path::new(
            "tests/config/style-edition/unstable-style-edition",
        ));
        options.edition = Some(Edition::Edition2024);
        let config = get_config(config_file, Some(options));
        assert_eq!(config.edition(), Edition::Edition2024);
        assert_eq!(config.style_edition(), StyleEdition::Edition2024);
    }

    #[stable_only_test]
    #[test]
    fn stable_ignore_unstable_style_edition_fallback_to_stable_edition_defaults() {
        // `unstable-style-edition-and-stable-edition` sets `style_edition=2027` + `edition=2024`.
        let config_file = Some(Path::new(
            "tests/config/style-edition/unstable-style-edition-and-stable-edition",
        ));
        let config = get_config(config_file, Some(GetOptsOptions::default()));
        assert_eq!(config.edition(), Edition::Edition2024);
        assert_eq!(config.style_edition(), StyleEdition::Edition2024);
    }

    #[stable_only_test]
    #[test]
    fn stable_ignore_unstable_style_edition_fallback_to_stable_edition_defaults_opt_precedence() {
        // `unstable-style-edition-and-stable-edition` sets `style_edition=2027` + `edition=2024`.
        let config_file = Some(Path::new(
            "tests/config/style-edition/unstable-style-edition-and-stable-edition",
        ));
        let mut options = GetOptsOptions::default();
        options.edition = Some(Edition::Edition2021);
        let config = get_config(config_file, Some(options));
        assert_eq!(config.edition(), Edition::Edition2021);
        assert_eq!(config.style_edition(), StyleEdition::Edition2015);
    }

    // FIXME: close `--config` stability gating loophole.
    #[stable_only_test]
    #[test]
    fn config_flag_silently_accepts_unstable_options_on_stable() {
        let mut options = GetOptsOptions::default();
        options.edition = Some(Edition::Edition2024);
        // `--config=style_edition=2027`
        options.inline_config = HashMap::from([("style_edition".to_owned(), "2027".to_owned())]);
        let config = get_config(None, Some(options));
        assert_eq!(config.edition(), Edition::Edition2024);
        assert_eq!(config.style_edition(), StyleEdition::Edition2027);
    }
}
