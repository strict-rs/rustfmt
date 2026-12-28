## How to build and test

Use the nightly pinned in `rust-toolchain.toml` with `rustc-dev` and `llvm-tools`. A host that links `rustfmt-embed` needs the same compiler and its matching runtime libraries.

This fork sets no minimum publication age for Cargo dependencies. The formatter and its runner can use newly published dependencies as soon as their configured registries offer them. Renovate checks for Cargo updates weekly.

The formatter, `rustfmt-config_proc_macro`, and `rustfmt-embed` share the root `Cargo.lock`. Cargo reads the public `cargo-upgrade` index configured in `.cargo/config.toml`. Configure a Cargo credential provider and use `cargo login --registry cargo-upgrade` if the index requests authentication.

Run `cargo build --workspace` to build the formatter and embedding library. Run `RUSTFMT_CI=1 cargo test --workspace` to exercise the linked formatter, CLI parity, and response-file transport. The transport threshold is selected at compile time.

The private CI driver, comparison tool, and extension runner each own a separate manifest and lockfile. Run `cargo test --manifest-path ci/Cargo.toml` and `cargo test --manifest-path diff_check/Cargo.toml` for the auxiliary tools. With Template and its runner dependencies available, run `just fmt`, `just check`, `just lint stask`, and `RUSTFMT_CI=1 just test-all` for the product and runner.

To run the formatter from this checkout, use `cargo run --bin rustfmt -- filename`.
