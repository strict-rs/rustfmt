//! Shared Cargo-fmt command preparation.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

pub use cargo_metadata::Edition;
use clap::{CommandFactory, Parser};
use thiserror::Error;

use crate::is_nightly_channel;

static MESSAGE_FORMATS: LazyLock<&str> = LazyLock::new(|| {
    if is_nightly_channel!() {
        "short|json|human"
    } else {
        "short|human"
    }
});

#[derive(Parser)]
#[command(
    disable_version_flag = true,
    bin_name = "cargo fmt",
    about = "This utility formats all bin and lib files of \
             the current crate using rustfmt."
)]
#[command(styles = clap_cargo::style::CLAP_STYLING)]
struct Opts {
    /// No output printed to stdout
    #[arg(short = 'q', long = "quiet")]
    quiet: bool,

    /// Use verbose output
    #[arg(short = 'v', long = "verbose")]
    verbose: bool,

    /// Print rustfmt version and exit
    #[arg(long = "version")]
    version: bool,

    /// Specify package to format
    #[arg(
        short = 'p',
        long = "package",
        value_name = "package",
        num_args = 1..
    )]
    packages: Vec<String>,

    /// Specify path to Cargo.toml
    #[arg(long = "manifest-path", value_name = "manifest-path")]
    manifest_path: Option<PathBuf>,

    #[arg(
        long = "message-format",
        value_name = "message-format",
        help = format!("Specify message-format: {}", *MESSAGE_FORMATS)
    )]
    message_format: Option<String>,

    /// Options passed to rustfmt
    // 'raw = true' to make `--` explicit.
    #[arg(id = "rustfmt_options", raw = true)]
    rustfmt_options: Vec<String>,

    /// Format all packages, and also their local path-based dependencies
    #[arg(long = "all")]
    format_all: bool,

    /// Run rustfmt in check mode
    #[arg(long = "check")]
    check: bool,
}

/// Cargo-fmt argument and target discovery failures.
#[derive(Debug, Error)]
pub enum PrepareError {
    /// The Cargo-fmt command line was invalid.
    #[error(transparent)]
    Arguments(#[from] clap::Error),
    /// The current directory or its manifest could not be resolved.
    #[error(transparent)]
    Path(#[from] io::Error),
    /// Both verbosity flags were supplied.
    #[error("quiet mode and verbose mode are not compatible")]
    ConflictingVerbosity,
    /// An invalid output mode was requested.
    #[error("{0}")]
    MessageFormat(String),
    /// The manifest argument did not name a Cargo manifest.
    #[error("the manifest-path must be a path to a Cargo.toml file")]
    InvalidManifest(PathBuf),
    /// Cargo's offline and regular metadata attempts both failed.
    #[error("{source}")]
    Metadata {
        /// Directory passed to both Cargo invocations.
        directory: PathBuf,
        /// Explicit manifest passed to Cargo, when supplied.
        manifest: Option<PathBuf>,
        /// Failure from the offline attempt.
        offline: Box<cargo_metadata::Error>,
        /// Failure from the regular attempt.
        source: Box<cargo_metadata::Error>,
    },
    /// A selected package was absent.
    #[error("package `{0}` is not a member of the workspace")]
    MissingPackage(String),
    /// Selection resolved to no Rust targets.
    #[error("Failed to find targets")]
    NoTargets,
}

/// Cargo-fmt's parsed operation.
pub enum Operation {
    /// Cargo-fmt help, with its rendered output and exit status from Clap.
    Help(clap::Error),
    /// A forwarded Rustfmt help, version, or configuration request.
    Info(Vec<String>),
    /// An ordered batch of Cargo targets and formatter options.
    Format(FormatPlan),
}

/// Resolved inputs to the formatter.
pub struct FormatPlan {
    /// Cargo-fmt output verbosity.
    pub verbosity: Verbosity,
    /// Cargo targets grouped in stable edition and path order.
    pub editions: BTreeMap<Edition, Vec<Target>>,
    /// Options passed verbatim to Rustfmt after the Cargo edition option.
    pub rustfmt_args: Vec<String>,
}

/// Parse Cargo-fmt arguments and discover the selected targets.
///
/// # Errors
///
/// Returns the typed argument or Cargo discovery failure.
pub fn prepare(directory: &Path, args: Vec<OsString>) -> Result<Operation, PrepareError> {
    let opts = match Opts::try_parse_from(std::iter::once(OsString::from("cargo-fmt")).chain(args))
    {
        Ok(opts) => opts,
        Err(error) if error.kind() == clap::error::ErrorKind::DisplayHelp => {
            return Ok(Operation::Help(error));
        }
        Err(error) => return Err(error.into()),
    };
    let verbosity = match (opts.verbose, opts.quiet) {
        (false, false) => Verbosity::Normal,
        (false, true) => Verbosity::Quiet,
        (true, false) => Verbosity::Verbose,
        (true, true) => return Err(PrepareError::ConflictingVerbosity),
    };

    if opts.version {
        return Ok(Operation::Info(vec![String::from("--version")]));
    }
    if opts.rustfmt_options.iter().any(|s| {
        ["--print-config", "-h", "--help", "-V", "--version"].contains(&s.as_str())
            || s.starts_with("--help=")
            || s.starts_with("--print-config=")
    }) {
        return Ok(Operation::Info(opts.rustfmt_options));
    }

    let strategy = CargoFmtStrategy::from_opts(&opts);
    let mut rustfmt_args = opts.rustfmt_options;
    if opts.check && !rustfmt_args.iter().any(|arg| arg == "--check") {
        rustfmt_args.push(String::from("--check"));
    }
    if let Some(message_format) = opts.message_format {
        convert_message_format_to_rustfmt_args(&message_format, &mut rustfmt_args)
            .map_err(PrepareError::MessageFormat)?;
    }

    let manifest = match opts.manifest_path {
        Some(path) if path.file_name().is_some_and(|name| name == "Cargo.toml") => {
            Some(directory.join(path))
        }
        Some(path) => return Err(PrepareError::InvalidManifest(path)),
        None => None,
    };
    let targets = get_targets(&strategy, directory, manifest.as_deref())?;
    let editions = targets
        .into_iter()
        .fold(BTreeMap::new(), |mut groups, target| {
            groups
                .entry(target.edition)
                .or_insert_with(Vec::new)
                .push(target);
            groups
        });

    Ok(Operation::Format(FormatPlan {
        verbosity,
        editions,
        rustfmt_args,
    }))
}

/// Write Cargo-fmt's verbose target list in path order.
///
/// # Errors
///
/// Returns an error if writing the target list fails.
pub fn write_targets(plan: &FormatPlan, output: &mut impl io::Write) -> io::Result<()> {
    let targets = plan.editions.values().flatten().collect::<BTreeSet<_>>();
    for target in targets {
        writeln!(
            output,
            "[{} ({})] {:?}",
            target.kind, target.edition, target.path
        )?;
    }
    Ok(())
}

/// Render usage following a standalone Cargo-fmt error.
pub fn usage() -> String {
    Opts::command().after_help("").render_help().to_string()
}

#[cfg(test)]
mod tests;

fn convert_message_format_to_rustfmt_args(
    message_format: &str,
    rustfmt_args: &mut Vec<String>,
) -> Result<(), String> {
    let mut contains_emit_mode = false;
    let mut contains_check = false;
    let mut contains_list_files = false;
    for arg in rustfmt_args.iter() {
        if arg.starts_with("--emit") {
            contains_emit_mode = true;
        }
        if arg == "--check" {
            contains_check = true;
        }
        if arg == "-l" || arg == "--files-with-diff" {
            contains_list_files = true;
        }
    }
    match message_format {
        "short" => {
            if !contains_list_files {
                rustfmt_args.push(String::from("-l"));
            }
            Ok(())
        }
        "json" => {
            if !is_nightly_channel!() {
                return Err(String::from(
                    "--message-format json is only supported in nightly builds",
                ));
            }
            if contains_emit_mode {
                return Err(String::from(
                    "cannot include --emit arg when --message-format is set to json",
                ));
            }
            if contains_check {
                return Err(String::from(
                    "cannot include --check arg when --message-format is set to json",
                ));
            }
            rustfmt_args.push(String::from("--emit"));
            rustfmt_args.push(String::from("json"));
            Ok(())
        }
        "human" => Ok(()),
        _ => Err(format!(
            "invalid --message-format value: {message_format}. Allowed values are: \
                {}",
            *MESSAGE_FORMATS
        )),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verbosity {
    /// Write the Cargo target and invocation details.
    Verbose,
    /// Write normal formatter output.
    Normal,
    /// Suppress formatter stdout.
    Quiet,
}

/// Target uses a `path` field for equality and hashing.
#[derive(Debug)]
pub struct Target {
    /// A path to the main source file of the target.
    pub path: PathBuf,
    /// A kind of target (e.g., lib, bin, example, ...).
    kind: String,
    /// Rust edition for this target.
    edition: Edition,
}

impl Target {
    fn from_target(target: &cargo_metadata::Target) -> Self {
        let path = PathBuf::from(&target.src_path);
        let canonicalized = fs::canonicalize(&path).unwrap_or(path);

        Target {
            path: canonicalized,
            kind: target.kind[0].to_string(),
            edition: target.edition,
        }
    }
}

impl PartialEq for Target {
    fn eq(&self, other: &Target) -> bool {
        self.path == other.path
    }
}

impl PartialOrd for Target {
    fn partial_cmp(&self, other: &Target) -> Option<Ordering> {
        Some(self.path.cmp(&other.path))
    }
}

impl Ord for Target {
    fn cmp(&self, other: &Target) -> Ordering {
        self.path.cmp(&other.path)
    }
}

impl Eq for Target {}

impl Hash for Target {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.path.hash(state);
    }
}

#[derive(Debug, PartialEq, Eq)]
enum CargoFmtStrategy {
    /// Format every packages and dependencies.
    All,
    /// Format packages that are specified by the command line argument.
    Some(Vec<String>),
    /// Format the root packages only.
    Root,
}

impl CargoFmtStrategy {
    fn from_opts(opts: &Opts) -> CargoFmtStrategy {
        match (opts.format_all, opts.packages.is_empty()) {
            (false, true) => CargoFmtStrategy::Root,
            (true, _) => CargoFmtStrategy::All,
            (false, false) => CargoFmtStrategy::Some(opts.packages.clone()),
        }
    }
}

/// Based on the specified `CargoFmtStrategy`, returns a set of main source files.
fn get_targets(
    strategy: &CargoFmtStrategy,
    directory: &Path,
    manifest_path: Option<&Path>,
) -> Result<BTreeSet<Target>, PrepareError> {
    let mut targets = BTreeSet::new();

    match *strategy {
        CargoFmtStrategy::Root => get_targets_root_only(directory, manifest_path, &mut targets)?,
        CargoFmtStrategy::All => {
            get_targets_recursive(directory, manifest_path, &mut targets, &mut BTreeSet::new())?
        }
        CargoFmtStrategy::Some(ref hitlist) => {
            get_targets_with_hitlist(directory, manifest_path, hitlist, &mut targets)?
        }
    }

    if targets.is_empty() {
        Err(PrepareError::NoTargets)
    } else {
        Ok(targets)
    }
}

fn get_targets_root_only(
    directory: &Path,
    manifest_path: Option<&Path>,
    targets: &mut BTreeSet<Target>,
) -> Result<(), PrepareError> {
    let metadata = get_cargo_metadata(directory, manifest_path)?;
    // `workspace_root_path` is the path to the workspace's root directory
    let workspace_root_path = PathBuf::from(&metadata.workspace_root).canonicalize()?;
    let (in_workspace_root, current_dir_manifest) = if let Some(target_manifest) = manifest_path {
        // `target_manifest` is the canonicalized path to a `Cargo.toml` file
        let target_manifest = target_manifest.canonicalize()?;
        (
            target_manifest
                .parent()
                .is_some_and(|manifest_dir| workspace_root_path == manifest_dir),
            target_manifest,
        )
    } else {
        let current_dir = directory.canonicalize()?;
        (
            workspace_root_path == current_dir,
            current_dir.join("Cargo.toml"),
        )
    };

    let package_targets = match metadata.packages.len() {
        1 => metadata.packages.into_iter().next().unwrap().targets,
        _ => metadata
            .packages
            .into_iter()
            .filter(|p| {
                in_workspace_root
                    || PathBuf::from(&p.manifest_path)
                        .canonicalize()
                        .unwrap_or_default()
                        == current_dir_manifest
            })
            .flat_map(|p| p.targets)
            .collect(),
    };

    for target in package_targets {
        targets.insert(Target::from_target(&target));
    }

    Ok(())
}

fn get_targets_recursive(
    directory: &Path,
    manifest_path: Option<&Path>,
    targets: &mut BTreeSet<Target>,
    visited: &mut BTreeSet<PathBuf>,
) -> Result<(), PrepareError> {
    let metadata = get_cargo_metadata(directory, manifest_path)?;
    for package in &metadata.packages {
        add_targets(&package.targets, targets);

        // Look for local dependencies using information available since cargo v1.51
        // It's theoretically possible someone could use a newer version of rustfmt with
        // a much older version of `cargo`, but we don't try to explicitly support that scenario.
        // If someone reports an issue with path-based deps not being formatted, be sure to
        // confirm their version of `cargo` (not `cargo-fmt`) is >= v1.51
        // https://github.com/rust-lang/cargo/pull/8994
        for dependency in &package.dependencies {
            let Some(path) = &dependency.path else {
                continue;
            };
            let manifest_path = PathBuf::from(path).join("Cargo.toml");
            if manifest_path.exists()
                && !metadata
                    .packages
                    .iter()
                    .any(|p| p.manifest_path.eq(&manifest_path))
                && visited.insert(manifest_path.clone())
            {
                get_targets_recursive(directory, Some(&manifest_path), targets, visited)?;
            }
        }
    }

    Ok(())
}

fn get_targets_with_hitlist(
    directory: &Path,
    manifest_path: Option<&Path>,
    hitlist: &[String],
    targets: &mut BTreeSet<Target>,
) -> Result<(), PrepareError> {
    let metadata = get_cargo_metadata(directory, manifest_path)?;
    let mut workspace_hitlist: BTreeSet<&str> =
        BTreeSet::from_iter(hitlist.into_iter().map(|s| s.as_str()));

    for package in metadata.packages {
        if workspace_hitlist.remove(package.name.as_ref()) {
            for target in package.targets {
                targets.insert(Target::from_target(&target));
            }
        }
    }

    match workspace_hitlist.first() {
        Some(package) => Err(PrepareError::MissingPackage((*package).to_owned())),
        None => Ok(()),
    }
}

fn add_targets(target_paths: &[cargo_metadata::Target], targets: &mut BTreeSet<Target>) {
    for target in target_paths {
        targets.insert(Target::from_target(target));
    }
}

fn get_cargo_metadata(
    directory: &Path,
    manifest: Option<&Path>,
) -> Result<cargo_metadata::Metadata, PrepareError> {
    let mut command = cargo_metadata::MetadataCommand::new();
    command.current_dir(directory).no_deps();
    if let Some(manifest) = manifest {
        command.manifest_path(manifest);
    }
    command.other_options(vec![String::from("--offline")]);
    match command.exec() {
        Ok(metadata) => Ok(metadata),
        Err(offline) => {
            command.other_options(Vec::new());
            command.exec().map_err(|source| PrepareError::Metadata {
                directory: directory.to_owned(),
                manifest: manifest.map(Path::to_owned),
                offline: Box::new(offline),
                source: Box::new(source),
            })
        }
    }
}
