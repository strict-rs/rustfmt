//! Consumer-owned registry for `just x <name>` commands.

/// Build this repository's intentionally empty extension registry.
///
/// # Errors
///
/// Returns a typed registration error if the controlled `x` router metadata
/// is invalid.
#[allow(
    clippy::single_call_fn,
    reason = "this module owns the registration of repository-specific extension commands"
)]
pub fn commands() -> template_stask::RegistryResult<()> {
    template_stask::empty_registry("rustfmt extensions")
}
