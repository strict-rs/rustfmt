<!-- Do not edit; generated file. -->

# rustfmt-config_proc_macro

Rustfmt uses the `config_type` attribute on configuration enums. The macro reads the variants at compile time and generates parsing, display, and serialization support. It also generates the documentation hints and stability checks that Rustfmt uses when it reads a configuration file.

## Configuration tests

Use `nightly_only_test` or `stable_only_test` on a test that exercises behavior specific to a release channel. The macros select tests using `CFG_RELEASE_CHANNEL`. An unset channel selects nightly behavior.

To inspect the generated configuration code, enable the `debug-with-rustfmt` feature and set `RUSTFMT_DEBUG_CONFIG_MACROS=1` when compiling the macro crate.
