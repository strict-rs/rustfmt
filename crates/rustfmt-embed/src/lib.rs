//! Embed the fork's Cargo-aware formatter using the same nightly compiler and
//! runtime libraries as `rustfmt-nightly`. Cargo metadata discovers targets
//! from the request's directory. Formatting and reporting run in the host.

#![feature(rustc_private)]

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::Path;

use rustfmt_nightly::cargo_fmt::{self as planning, FormatPlan, Operation, Verbosity};
pub use rustfmt_nightly::cargo_fmt::{Edition, PrepareError};
use rustfmt_nightly::driver::{self, DriverIo};
pub use rustfmt_nightly::driver::{FileResult, RunFailure, RunKind, RunReport};
use thiserror::Error;

/// The inputs that would ordinarily be supplied to `cargo fmt`.
#[derive(Debug)]
pub struct CargoFmtRequest<'a> {
    /// Base directory for discovery and all caller-relative paths.
    pub invocation_dir: &'a Path,
    /// Optional manifest argument, relative to the invocation directory.
    pub manifest_path: Option<&'a Path>,
    /// Arguments after `cargo fmt`, including any `--` separator.
    pub args: &'a [OsString],
}

/// The host's output destinations and color capabilities.
pub struct CargoFmtIo<'a> {
    /// Formatter output, including diffs and configured emitted data.
    pub stdout: &'a mut dyn Write,
    /// Diagnostics and warnings.
    pub stderr: &'a mut dyn Write,
    /// Whether stdout supports color.
    pub stdout_color: bool,
    /// Whether stderr supports color.
    pub stderr_color: bool,
}

/// The formatter's native observation from one edition group.
#[derive(Debug)]
pub struct EditionResult {
    /// Cargo's edition for the target group.
    pub edition: Edition,
    /// Formatter report or error, with all observations from this group.
    pub result: Result<RunReport, Box<RunFailure>>,
}

/// The result of an invocation that completed without an operational error.
#[derive(Debug)]
pub enum CargoFmtOutcome {
    /// Printed help, version, or configuration information.
    Information,
    /// Formatted files or emitted output.
    Formatted(Vec<EditionResult>),
    /// Verified that selected files satisfy the check.
    Clean(Vec<EditionResult>),
    /// A check found differences or opt-in check errors.
    NeedsFormatting(Vec<EditionResult>),
}

/// Failure from command preparation or execution.
#[derive(Debug, Error)]
pub enum CargoFmtError {
    /// Could not resolve the invocation directory.
    #[error("could not resolve the Cargo-fmt invocation directory")]
    Directory(#[source] io::Error),
    /// Cargo-fmt arguments or target discovery failed.
    #[error(transparent)]
    Prepare(#[from] PrepareError),
    /// A Cargo-fmt informational output write failed.
    #[error("could not write Cargo-fmt output")]
    Output(#[source] io::Error),
    /// A Rustfmt informational operation failed.
    #[error(transparent)]
    Information(Box<RunFailure>),
    /// Either writing Cargo-fmt progress or running an edition failed.
    #[error("formatting one or more Cargo target groups failed")]
    Format {
        /// Every attempted edition and its outcome in execution order.
        editions: Vec<EditionResult>,
        /// An error while writing Cargo-fmt's own output.
        #[source]
        output: Option<io::Error>,
    },
}

/// Execute Cargo-aware formatting in this process.
///
/// # Errors
///
/// Returns argument, discovery, execution, and output errors. Completed
/// edition results remain available if a later edition encounters an error.
pub fn cargo_fmt(
    request: CargoFmtRequest<'_>,
    mut io: CargoFmtIo<'_>,
) -> Result<CargoFmtOutcome, CargoFmtError> {
    let directory =
        std::path::absolute(request.invocation_dir).map_err(CargoFmtError::Directory)?;
    let manifest_args = request.manifest_path.into_iter().flat_map(|path| {
        [
            OsString::from("--manifest-path"),
            path.as_os_str().to_owned(),
        ]
    });
    let args = manifest_args.chain(request.args.iter().cloned()).collect();

    match planning::prepare(&directory, args)? {
        Operation::Help(help) => {
            let help = help.render();
            write!(io.stdout, "{help}")
                .and_then(|()| io.stdout.flush())
                .map_err(CargoFmtError::Output)?;
            Ok(CargoFmtOutcome::Information)
        }
        Operation::Info(args) => {
            let mut input = io::empty();
            driver::run(
                &directory,
                &args,
                Vec::new(),
                DriverIo {
                    stdin: &mut input,
                    stdout: io.stdout,
                    stderr: io.stderr,
                    stdout_color: io.stdout_color,
                    stderr_color: io.stderr_color,
                },
            )
            .map_err(CargoFmtError::Information)?;
            Ok(CargoFmtOutcome::Information)
        }
        Operation::Format(plan) => format_targets(&directory, plan, &mut io),
    }
}

/// Run each edition group in the same order as the Cargo-fmt binary.
fn format_targets(
    directory: &Path,
    plan: FormatPlan,
    io: &mut CargoFmtIo<'_>,
) -> Result<CargoFmtOutcome, CargoFmtError> {
    if plan.verbosity == Verbosity::Verbose {
        planning::write_targets(&plan, &mut io.stdout).map_err(CargoFmtError::Output)?;
    }
    let mut completed = Vec::new();
    for (edition, targets) in plan.editions {
        let mut input = io::empty();
        let mut sink = io::sink();
        let mut args = vec![String::from("--edition"), edition.to_string()];
        args.extend(plan.rustfmt_args.iter().cloned());

        if plan.verbosity == Verbosity::Verbose {
            let verbose = (|| {
                write!(io.stdout, "rustfmt")?;
                for argument in &args {
                    write!(io.stdout, " {argument}")?;
                }
                for target in &targets {
                    write!(io.stdout, " {}", target.path.display())?;
                }
                writeln!(io.stdout)
            })();
            if let Err(output) = verbose {
                return Err(CargoFmtError::Format {
                    editions: completed,
                    output: Some(output),
                });
            }
        }
        let quiet = plan.verbosity == Verbosity::Quiet;
        let stdout: &mut dyn Write = if quiet { &mut sink } else { &mut *io.stdout };
        let files = targets.into_iter().map(|target| target.path).collect();
        let result = driver::run(
            directory,
            &args,
            files,
            DriverIo {
                stdin: &mut input,
                stdout,
                stderr: io.stderr,
                stdout_color: !quiet && io.stdout_color,
                stderr_color: io.stderr_color,
            },
        );
        completed.push(EditionResult { edition, result });
    }

    if completed.iter().any(|entry| entry.result.is_err()) {
        return Err(CargoFmtError::Format {
            editions: completed,
            output: None,
        });
    }
    let reports = completed
        .iter()
        .filter_map(|entry| entry.result.as_ref().ok());
    if reports.clone().any(RunReport::check_failed) {
        return Ok(CargoFmtOutcome::NeedsFormatting(completed));
    }
    if reports
        .clone()
        .any(|report| report.kind == driver::RunKind::Check)
    {
        return Ok(CargoFmtOutcome::Clean(completed));
    }
    if reports
        .clone()
        .all(|report| report.kind == driver::RunKind::Information)
    {
        return Ok(CargoFmtOutcome::Information);
    }
    Ok(CargoFmtOutcome::Formatted(completed))
}
