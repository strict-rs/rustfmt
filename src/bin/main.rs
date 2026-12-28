// Suppress jemalloc target feature warnings from `linker_messages`. Prebuilt jemalloc from
// rust-lang/rust CI uses older Apple clang toolchain that makes use of target features that were
// renamed in newer LLVM (in the case of local Apple clang).
#![cfg_attr(
    all(target_os = "macos", target_arch = "aarch64"),
    allow(linker_messages)
)]
#![feature(rustc_private)]

extern crate rustc_driver;

use std::env;
use std::io;
use std::process::ExitCode;

use rustfmt_nightly::driver::{self, DriverIo};

const BUG_REPORT_URL: &str = "https://github.com/rust-lang/rustfmt/issues/new?labels=bug";

// Override the C allocator in the same way that the `rustc` binary would do.
rustc_driver::override_c_allocator_in_binary!();

fn main() -> ExitCode {
    rustc_driver::install_ice_hook(BUG_REPORT_URL, |_| ());
    setup_tracing();

    let directory = match env::current_dir() {
        Ok(directory) => directory,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let args = env::args().skip(1).collect::<Vec<_>>();
    let stdout_color = term::stdout().is_some_and(|terminal| terminal.supports_color());
    let stderr_color = term::stderr().is_some_and(|terminal| terminal.supports_color());
    let streams = DriverIo {
        stdin: &mut io::stdin(),
        stdout: &mut io::stdout().lock(),
        stderr: &mut io::stderr().lock(),
        stdout_color,
        stderr_color,
    };
    match driver::run(&directory, &args, Vec::new(), streams) {
        Ok(report) if !report.check_failed() => ExitCode::SUCCESS,
        Ok(_) => ExitCode::FAILURE,
        Err(failure) => {
            if let Some(error) = failure.operation {
                eprintln!("{error:#}");
            }
            for error in [
                failure.finalization,
                failure.stdout_flush,
                failure.diagnostics,
            ]
            .into_iter()
            .flatten()
            {
                eprintln!("{error}");
            }
            ExitCode::FAILURE
        }
    }
}

fn setup_tracing() {
    use tracing_subscriber::EnvFilter;
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;
    use tracing_tree::HierarchicalLayer;

    let layer = HierarchicalLayer::default()
        .with_writer(std::io::stderr)
        .with_targets(true)
        .with_bracketed_fields(true)
        .with_indent_amount(2);

    tracing_subscriber::registry()
        .with(EnvFilter::from_env("RUSTFMT_LOG"))
        .with(layer)
        .init();
}
