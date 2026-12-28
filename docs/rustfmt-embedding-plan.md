# Expose `cargo fmt` through a separate `rustfmt-embed` crate

Add `crates/rustfmt-embed` to the fork’s `upgrade` workspace. The embedding host depends on `rustfmt-embed`, which depends on `rustfmt-nightly`. Keep both existing binaries in their current package. Share option parsing, target selection, and formatting with the binaries so upstream changes need to be reconciled in one place.

## Public API

- Expose `rustfmt_embed::cargo_fmt(request, io) -> Result<CargoFmtOutcome, CargoFmtError>`. The request accepts an explicit invocation directory, optional manifest path, and the arguments following `cargo fmt`, including the `--` separator. Route the supplied manifest through the existing argument parser so duplicate manifests are diagnosed.
- Accept caller-owned stdout and stderr writers and explicit terminal capabilities. Distinguish informational output, completed formatting or emission, clean checks, and checks that found differences. Preserve native failure causes and previous edition results.
- Use direct Rust linkage. Build the embedding host with the nightly pinned in `rust-toolchain.toml`, with `rustc-dev` and `llvm-tools`. The executable needs the matching `rustc_driver` runtime library.

## Implementation

1. Extract Cargo-fmt preparation from `src/cargo-fmt/main.rs`. Preserve early help and version, workspace and package selection, local path dependencies under `--all`, canonical-path deduplication, and ordered edition groups. Anchor all Cargo metadata runs to the invocation directory and manifest, including recursive lookups and offline-first retries.
2. Extract the callable driver from `src/bin/main.rs`. Share its grammar, option precedence, per-file configuration, checks, and emission. Resolve explicit paths, `--file-lines`, and user-supplied `@files` against the invocation directory. Keep global hook and tracing setup, console handles, and process status at the binary boundary.
3. Connect the embedding crate to the shared driver and pass typed target paths directly to a linked formatter session per edition. Keep the standalone executable override and long-command-line response files. Leave path-to-package scope resolution with the embedding application's adapter.
4. Route diffs, diagnostics, config warnings, and verbose output through the caller’s streams. Report startup and finalization errors. Preserve per-edition framing and quiet-mode file writes.

## Verification

- Characterize the existing CLI, then compare CLI and library against real fixtures for workspace-root and member invocations, repeated `-p`, external path dependencies, mixed editions, modules, and per-file configuration. Observe selected files, resulting bytes, stdout, stderr, and status.
- Exercise clean and dirty checks, write mode, JSON, help and version outside a workspace, invalid arguments, missing packages, parse errors, and writer failures. Check that check mode preserves input bytes and that later failures preserve earlier results.
- Run a direct consumer executable against two invocation roots in one process. Check independent paths and output, stable host working directory, and successful embedding with `RUSTFMT` pointing to a missing executable. Trace a run to verify that discovery launches `cargo metadata` and formatting runs in the host.
- Run `just fmt`, `just check`, `just lint stask`, and `RUSTFMT_CI=1 just test-all`. The transport tests select the response-file threshold when Cargo compiles the standalone frontend. Run the linked consumer executable directly with the matching compiler runtime library available.

## Source references

- The embedding API composes the shared target planner and per-edition Rustfmt driver. [Embedding entry point](../crates/rustfmt-embed/src/lib.rs) · [Cargo target planner](../src/cargo_fmt.rs) · [Rustfmt driver](../src/driver.rs)
- The linked tests exercise the public API and the Cargo-fmt suite compares the executable and linked paths on the same fixture. [Consumer tests](../crates/rustfmt-embed/tests/embedded.rs) · [CLI parity and transport tests](../tests/cargo-fmt/main.rs)
