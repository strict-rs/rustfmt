<!-- Do not edit; generated file. -->

# rustfmt-embed

`rustfmt_embed::cargo_fmt` runs the formatter in the calling process. It uses Cargo metadata to discover targets, groups them by edition, and sends output to the caller's writers.

## Check a workspace

Pass the working directory, an optional manifest path, and the arguments after `cargo fmt` in `CargoFmtRequest`. To check formatting, include `--check`. Supply separate output and diagnostic writers and their color capabilities in `CargoFmtIo`.

Match `CargoFmtOutcome::Clean` and `CargoFmtOutcome::NeedsFormatting` to distinguish a clean check from one that found differences. Both carry per-edition results. Inspect `CargoFmtError` for failures that prevent the operation from completing.

Build the host with the same nightly toolchain as `rustfmt-nightly`. Make the matching compiler libraries available at runtime, and keep Cargo on `PATH` for metadata discovery.
