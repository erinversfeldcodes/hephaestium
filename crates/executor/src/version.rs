//! The version the executor and its hook were built as, compiled in from the environment when a
//! release is built. One home, so that the executor can ask the hook in a worker image which
//! version it is and compare.

/// What a build reports when no version was compiled in.
pub const DEVELOPMENT_VERSION: &str = "0.0.0-dev";

/// The version of this build.
pub const VERSION: &str = match option_env!("HEPHAESTIUM_VERSION") {
    Some(version) if !version.is_empty() => version,
    _ => DEVELOPMENT_VERSION,
};
