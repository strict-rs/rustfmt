// Inspired by Paul Woolcock's cargo-fmt (https://github.com/pwoolcoc/cargo-fmt/).

#![feature(rustc_private)]
#![deny(warnings)]

use std::env;
use std::ffi::OsString;
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::process::Command;

use rustfmt_nightly::cargo_fmt::{self, FormatPlan, Operation, PrepareError, Verbosity};
use tempfile::NamedTempFile;

fn main() {
    let result = execute();
    let flush = io::stdout().flush();
    if let Err(error) = flush {
        eprintln!("{error}");
        std::process::exit(FAILURE);
    }
    std::process::exit(result);
}

const SUCCESS: i32 = 0;
const FAILURE: i32 = 1;

fn execute() -> i32 {
    let mut found_fmt = false;
    let args = env::args_os().skip(1).filter(|argument| {
        if found_fmt {
            true
        } else {
            found_fmt = argument == "fmt";
            !found_fmt
        }
    });

    let directory = match env::current_dir() {
        Ok(directory) => directory,
        Err(error) => {
            print_usage_to_stderr(&error.to_string());
            return FAILURE;
        }
    };
    match cargo_fmt::prepare(&directory, args.collect()) {
        Ok(Operation::Help(help)) | Err(PrepareError::Arguments(help)) => match help.print() {
            Ok(()) => help.exit_code(),
            Err(error) => {
                eprintln!("{error}");
                FAILURE
            }
        },
        Ok(Operation::Info(args)) => handle_command_status(get_rustfmt_info(&args)),
        Ok(Operation::Format(plan)) => handle_command_status(run_rustfmt(plan)),
        Err(error) => {
            print_usage_to_stderr(&error.to_string());
            FAILURE
        }
    }
}

fn rustfmt_command() -> Command {
    let rustfmt = match env::var_os("RUSTFMT") {
        Some(rustfmt) => PathBuf::from(rustfmt),
        None => env::current_exe()
            .expect("current executable path invalid")
            .with_file_name("rustfmt"),
    };

    Command::new(rustfmt)
}

fn print_usage_to_stderr(reason: &str) {
    eprintln!("{reason}");
    eprintln!("{}", cargo_fmt::usage());
}

fn handle_command_status(status: Result<i32, io::Error>) -> i32 {
    match status {
        Err(e) => {
            print_usage_to_stderr(&e.to_string());
            FAILURE
        }
        Ok(status) => status,
    }
}

fn get_rustfmt_info(args: &[String]) -> Result<i32, io::Error> {
    let mut command = rustfmt_command()
        .stdout(std::process::Stdio::inherit())
        .args(args)
        .spawn()
        .map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => io::Error::new(
                io::ErrorKind::Other,
                "Could not run rustfmt, please make sure it is in your PATH.",
            ),
            _ => e,
        })?;
    let result = command.wait()?;
    if result.success() {
        Ok(SUCCESS)
    } else {
        Ok(result.code().unwrap_or(SUCCESS))
    }
}

fn run_rustfmt(plan: FormatPlan) -> Result<i32, io::Error> {
    if plan.verbosity == Verbosity::Verbose {
        cargo_fmt::write_targets(&plan, &mut io::stdout())?;
    }
    let FormatPlan {
        editions,
        verbosity,
        rustfmt_args: fmt_args,
    } = plan;
    let mut status = vec![];
    for (edition, files) in editions {
        let files = files.into_iter().map(|target| target.path).collect();
        let stdout = if verbosity == Verbosity::Quiet {
            std::process::Stdio::null()
        } else {
            std::process::Stdio::inherit()
        };

        let (file_args, _tmpfile) = build_file_args(files)?;

        if verbosity == Verbosity::Verbose {
            // Note: the test cargo_fmt_arg_passing_via_at_path relies on the format of this output
            print!("rustfmt");
            print!(" --edition {edition}");
            fmt_args.iter().for_each(|f| print!(" {}", f));
            file_args.iter().for_each(|f| print!(" {}", f.display()));
            println!();
        }

        let mut command = rustfmt_command()
            .stdout(stdout)
            .args(file_args)
            // NOTE: edge case, we determine 'file_args' fits within the args limit, but then
            // following args are enough to overflow things and error out. Since we underestimate
            // the limit, and expect a relatively small number of args here, this should be very
            // unlikely
            .args(["--edition", edition.as_str()])
            .args(&fmt_args)
            .spawn()
            .map_err(|e| match e.kind() {
                io::ErrorKind::NotFound => io::Error::new(
                    io::ErrorKind::Other,
                    "Could not run rustfmt, please make sure it is in your PATH.",
                ),
                _ => e,
            })?;

        status.push(command.wait()?);
    }

    Ok(status
        .iter()
        .filter_map(|s| if s.success() { None } else { s.code() })
        .next()
        .unwrap_or(SUCCESS))
}

// Total length of file arguments after which we should avoid passing files as arguments to
// `rustfmt` and instead write them to a `@path` file. We do this because if the filename list is
// sufficiently long it can reach command line length limits when trying to pass them as arguments.
// But this "length" is platform dependent.
//
// On Windows the length is 32,767 UTF-16 **characters** (see `lpCommandLine` parameter to
// `CreateProcessA`), this argument is a single string, so it includes arguments and any
// quoting/escaping characters as well as spaces.
//
// Under POSIX this is `ARG_MAX` **bytes**, so at least `_POSIX_ARG_MAX` (=4096), in practice this
// will commonly be >100KiB. In POSIX this limit also includes the length of all environment
// variables, i.e. the length of argv[] and envp[].
//
// So, since Windows and POSIX define this widely differently, pick 24,000 as a value that should
// easily underestimate the limit. Since we're overestimating, and don't expect a large number of
// non-file args to `rustfmt`, we just ignore the length of those other args in our calculation.
const FILE_ARGS_LEN_MAX: usize = 24_000;

fn build_file_args(
    files: Vec<PathBuf>,
) -> Result<(Vec<PathBuf>, Option<NamedTempFile>), io::Error> {
    let file_args_len_max = if option_env!("RUSTFMT_CI").is_some() {
        env::var("_RUSTFMT_FILE_ARGS_LEN_MAX")
            // unwrap: branch is only reachable in testing
            .map(|s| s.parse::<usize>().unwrap())
            .unwrap_or(FILE_ARGS_LEN_MAX)
    } else {
        FILE_ARGS_LEN_MAX
    };

    let mut file_args_len = 0;
    for file in files.iter() {
        // rough approximation: assume OsStr::len as a cheap approximation of the character
        // count of the string. More accurate values could be obtained by encoding via
        // `std::ffi` (but this is more expensive for not much gain). Add `1` to account for the
        // space separating args in the string in Windows.
        file_args_len += file.as_os_str().len() + 1;

        if file_args_len > file_args_len_max {
            break;
        }
    }

    if file_args_len <= file_args_len_max {
        // args all fit in command line
        return Ok((files, None));
    };

    let mut writer = BufWriter::new(NamedTempFile::new()?);
    for file in files.iter() {
        match file.as_os_str().to_str() {
            None => {
                // not sure we can actually get here: `files` is taken from targets generated
                // from `cargo metadata` and `cargo` doesn't support non UTF-8 names in paths
                return Err(io::Error::new(
                    io::ErrorKind::Other,
                    format!(
                        "cannot parse filename with non-UTF-8 character, file: {}",
                        file.display()
                    ),
                ));
            }
            Some(s) if s.contains('\n') => {
                // Args are read line-by-line from `@path` so filenames containing a newline
                // should not be written there
                return Err(io::Error::new(
                    io::ErrorKind::Other,
                    format!(
                        "refusing to pass file path containing newline as arg, file: {}",
                        file.display()
                    ),
                ));
            }
            Some(s) => write!(writer, "{s}\n")?,
        };
    }
    // Flush and remove the `BufWriter` so we can pass ownership of the temp file to the caller.
    let at_file = writer.into_inner()?;

    let mut at_file_path = OsString::from("@");
    at_file_path.push(at_file.path().as_os_str());

    Ok((vec![PathBuf::from(at_file_path)], Some(at_file)))
}
