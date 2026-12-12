#![feature(rustc_private)]

use std::ffi::OsString;
use std::fmt::Debug;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use rustfmt_embed::{CargoFmtError, CargoFmtIo, CargoFmtOutcome, CargoFmtRequest, cargo_fmt};
use tempfile::TempDir;
use thiserror::Error;

const DIRTY: &str = "pub fn   value( )->u8 { 3 }\n";
const CLEAN: &str = "pub fn value() -> u8 {\n    3\n}\n";

#[derive(Debug, Error)]
enum TestError<T: Debug> {
    #[error(transparent)]
    Fixture(#[from] io::Error),
    #[error("{context}: {observed:?}")]
    Behavior {
        context: &'static str,
        observed: Box<T>,
    },
}

impl<T: Debug> TestError<T> {
    fn check(
        observed: T,
        context: &'static str,
        matches: impl FnOnce(&T) -> bool,
    ) -> Result<(), Self> {
        if matches(&observed) {
            Ok(())
        } else {
            Err(Self::Behavior {
                context,
                observed: Box::new(observed),
            })
        }
    }
}

#[derive(Debug)]
struct Invocation {
    outcome: Result<CargoFmtOutcome, CargoFmtError>,
    stdout: String,
    stderr: String,
}

fn invoke(directory: &Path, manifest: Option<&Path>, args: &[&str]) -> Invocation {
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let outcome = cargo_fmt(
        CargoFmtRequest {
            invocation_dir: directory,
            manifest_path: manifest,
            args: &args.iter().map(OsString::from).collect::<Vec<_>>(),
        },
        CargoFmtIo {
            stdout: &mut stdout,
            stderr: &mut stderr,
            stdout_color: false,
            stderr_color: false,
        },
    );
    Invocation {
        outcome,
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    }
}

fn package(
    directory: &Path,
    name: &str,
    edition: &str,
    manifest_tail: &str,
    source: &str,
) -> io::Result<PathBuf> {
    fs::create_dir_all(directory.join("src"))?;
    fs::write(
        directory.join("Cargo.toml"),
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n\
             edition = \"{edition}\"\n{manifest_tail}\n"
        ),
    )?;
    let file = directory.join("src/lib.rs");
    fs::write(&file, source)?;
    Ok(file)
}

type WorkspaceObservation = (Invocation, Invocation, Invocation, String, String, String);

#[test]
fn member_package_and_recursive_selection() -> Result<(), TestError<WorkspaceObservation>> {
    let temp = TempDir::new()?;
    let workspace = temp.path().join("workspace");
    let alpha = workspace.join("alpha");
    let beta = workspace.join("beta");
    let alpha_file = package(
        &alpha,
        "alpha",
        "2018",
        "[dependencies]\nexternal = { path = \"../../external\" }",
        DIRTY,
    )?;
    let beta_file = package(&beta, "beta", "2024", "", DIRTY)?;
    let external_file = package(
        &temp.path().join("external"),
        "external",
        "2021",
        "[workspace]",
        DIRTY,
    )?;
    fs::write(
        workspace.join("Cargo.toml"),
        "[workspace]\nresolver = \"3\"\nmembers = [\"alpha\", \"beta\"]\n",
    )?;
    fs::write(alpha.join("src/lib.rs"), format!("{DIRTY}mod child;\n"))?;
    fs::write(alpha.join("src/child.rs"), DIRTY)?;

    let member = invoke(&alpha, None, &["--check", "--message-format", "short"]);
    let selected = invoke(
        &workspace,
        None,
        &[
            "-p",
            "alpha",
            "-p",
            "beta",
            "--check",
            "--message-format",
            "short",
        ],
    );
    let recursive = invoke(
        &workspace,
        None,
        &["--all", "--check", "--message-format", "short"],
    );
    TestError::check(
        (
            member,
            selected,
            recursive,
            fs::read_to_string(alpha_file)?,
            fs::read_to_string(beta_file)?,
            fs::read_to_string(external_file)?,
        ),
        "check mode covers the selected targets, child modules and dependencies",
        |(member, selected, recursive, alpha, beta, external)| {
            use CargoFmtOutcome::NeedsFormatting;
            let explicit = &selected.outcome;
            let all = &recursive.outcome;
            matches!(member.outcome, Ok(CargoFmtOutcome::NeedsFormatting(_)))
                && member.stdout.contains("child.rs")
                && member.stdout.lines().count() == 2
                && matches!(explicit, Ok(NeedsFormatting(entries)) if entries.len() == 2)
                && selected.stdout.lines().count() == 3
                && matches!(all, Ok(NeedsFormatting(entries)) if entries.len() == 3)
                && recursive.stdout.lines().count() == 4
                && alpha == &format!("{DIRTY}mod child;\n")
                && beta == DIRTY
                && external == DIRTY
        },
    )
}

type DirectoryObservation = (
    Invocation,
    Invocation,
    Invocation,
    String,
    String,
    PathBuf,
    PathBuf,
);

#[test]
fn writes_use_the_explicit_directory_and_config() -> Result<(), TestError<DirectoryObservation>> {
    let first = TempDir::new()?;
    let second = TempDir::new()?;
    let before = std::env::current_dir()?;
    let first_file = package(first.path(), "first", "2024", "[workspace]", DIRTY)?;
    let second_file = package(second.path(), "second", "2024", "[workspace]", DIRTY)?;
    fs::write(first.path().join("rustfmt.toml"), "tab_spaces = 2\n")?;
    fs::write(second.path().join("explicit.toml"), "hard_tabs = true\n")?;
    fs::write(second.path().join("args"), "--config-path\nexplicit.toml\n")?;

    let first_run = invoke(first.path(), None, &["--quiet"]);
    let second_run = invoke(
        second.path(),
        Some(Path::new("Cargo.toml")),
        &["--", "@args"],
    );
    let clean = invoke(first.path(), None, &["--check"]);
    TestError::check(
        (
            first_run,
            second_run,
            clean,
            fs::read_to_string(first_file)?,
            fs::read_to_string(second_file)?,
            before,
            std::env::current_dir()?,
        ),
        "two invocations in the same process apply their own configuration without moving the host",
        |(first, second, clean, first_text, second_text, before, after)| {
            matches!(first.outcome, Ok(CargoFmtOutcome::Formatted(_)))
                && first.stdout.is_empty()
                && matches!(second.outcome, Ok(CargoFmtOutcome::Formatted(_)))
                && matches!(clean.outcome, Ok(CargoFmtOutcome::Clean(_)))
                && first_text == "pub fn value() -> u8 {\n  3\n}\n"
                && second_text == "pub fn value() -> u8 {\n\t3\n}\n"
                && before == after
        },
    )
}

#[test]
fn information_and_argument_failures_do_not_need_a_manifest()
-> Result<(), TestError<[Invocation; 4]>> {
    let temp = TempDir::new()?;
    TestError::check(
        [
            invoke(temp.path(), None, &["--help"]),
            invoke(temp.path(), None, &["--version"]),
            invoke(temp.path(), None, &["--bogus"]),
            invoke(
                temp.path(),
                Some(Path::new("Cargo.toml")),
                &["--manifest-path", "other/Cargo.toml"],
            ),
        ],
        "help and version render successfully and bad arguments return preparation errors",
        |[help, version, invalid, duplicate]| {
            matches!(help.outcome, Ok(CargoFmtOutcome::Information))
                && help.stdout.contains("Usage: cargo fmt")
                && matches!(version.outcome, Ok(CargoFmtOutcome::Information))
                && version.stdout.starts_with("rustfmt ")
                && matches!(invalid.outcome, Err(CargoFmtError::Prepare(_)))
                && matches!(duplicate.outcome, Err(CargoFmtError::Prepare(_)))
        },
    )
}

struct FailingWriter;

impl Write for FailingWriter {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::Error::from(io::ErrorKind::BrokenPipe))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

type OutputObservation = (
    Invocation,
    Invocation,
    Result<CargoFmtOutcome, CargoFmtError>,
    String,
);

#[test]
fn json_preserves_files_and_exposes_footer_failure() -> Result<(), TestError<OutputObservation>> {
    let temp = TempDir::new()?;
    let file = package(temp.path(), "json", "2024", "[workspace]", CLEAN)?;
    let missing = invoke(temp.path(), None, &["-p", "missing"]);
    let json = invoke(temp.path(), None, &["--message-format", "json"]);
    let args = [OsString::from("--message-format"), OsString::from("json")];
    let failed = cargo_fmt(
        CargoFmtRequest {
            invocation_dir: temp.path(),
            manifest_path: None,
            args: &args,
        },
        CargoFmtIo {
            stdout: &mut FailingWriter,
            stderr: &mut io::sink(),
            stdout_color: false,
            stderr_color: false,
        },
    );
    TestError::check(
        (missing, json, failed, fs::read_to_string(file)?),
        "JSON is finalized on success and a failed footer retains the completed input report",
        |(missing, json, failed, content)| {
            let footer_failed = match failed {
                Err(CargoFmtError::Format { editions, .. }) => {
                    editions.first().is_some_and(|entry| {
                        entry.result.as_ref().is_err_and(|failure| {
                            let error = failure.finalization.as_ref().map(io::Error::kind);
                            error == Some(io::ErrorKind::BrokenPipe)
                                && failure.report.files.len() == 1
                        })
                    })
                }
                Ok(_) | Err(_) => false,
            };
            matches!(missing.outcome, Err(CargoFmtError::Prepare(_)))
                && matches!(json.outcome, Ok(CargoFmtOutcome::Formatted(_)))
                && json.stdout == "[]\n"
                && footer_failed
                && content == CLEAN
        },
    )
}

type PartialObservation = (Invocation, String, String);

#[test]
fn parser_failure_retains_earlier_edition_results() -> Result<(), TestError<PartialObservation>> {
    let temp = TempDir::new()?;
    let good = package(&temp.path().join("good"), "good", "2018", "", DIRTY)?;
    let bad = package(&temp.path().join("bad"), "bad", "2024", "", "fn broken(\n")?;
    fs::write(
        temp.path().join("Cargo.toml"),
        "[workspace]\nresolver = \"3\"\nmembers = [\"good\", \"bad\"]\n",
    )?;
    TestError::check(
        (
            invoke(temp.path(), None, &[]),
            fs::read_to_string(good)?,
            fs::read_to_string(bad)?,
        ),
        "parser diagnostics and earlier edition results reach the caller",
        |(run, good, bad)| {
            let edition_results = match &run.outcome {
                Err(CargoFmtError::Format { editions, .. }) => {
                    editions.len() == 2
                        && editions.first().is_some_and(|entry| entry.result.is_ok())
                        && editions.last().is_some_and(|entry| {
                            entry
                                .result
                                .as_ref()
                                .is_err_and(|failure| failure.report.has_parsing_errors)
                        })
                }
                Ok(_) | Err(_) => false,
            };
            good == CLEAN
                && bad == "fn broken(\n"
                && run.stderr.contains("unclosed delimiter")
                && edition_results
        },
    )
}
