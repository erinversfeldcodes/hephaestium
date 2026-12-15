//! What a run in a container needs of its image: the command check, at a fixed path, built from
//! the same release as the executor and for the image's CPU architecture. It is asked once, before
//! the agent starts, so that an image without it stops the run with a message that says what to
//! do, and not by refusing every command the agent tries.

mod choice;

pub use self::choice::{Chosen, accepts, choose, choose_with};

use crate::hook::{IMAGE_PATH, version_of};
use crate::version::VERSION;

/// The architecture name a container runtime uses for this machine's CPU, which is the one the
/// Docker daemon of a developer's machine runs containers for.
fn host_architecture() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "amd64",
        other => other,
    }
}

/// Ask the run's image for its hook and compare it with this executor. Nothing is asked, and
/// nothing is wrong, where nothing is contained.
///
/// # Errors
///
/// What is wrong with the image, said with the image, the path, both versions and the
/// architecture where they are known, and what to do.
pub fn check() -> Result<(), String> {
    let Some(image) = heph::container::image() else {
        return Ok(());
    };
    let probed = heph::container::probe(&[IMAGE_PATH, "--version"]).map_err(|error| {
        format!(
            "the worker image {image} could not be asked for its command check at {IMAGE_PATH}, because docker could not be started: {error}"
        )
    })?;
    judge(
        &image,
        probed.as_ref(),
        heph::container::image_architecture().as_deref(),
    )
}

/// What a probe of the image's hook says of the image.
///
/// # Errors
///
/// The message, when the hook is missing, cannot run, is for another architecture or is another
/// version.
pub fn judge(
    image: &str,
    probed: Option<&heph::container::Probed>,
    architecture: Option<&str>,
) -> Result<(), String> {
    let found = architecture.unwrap_or("unknown");
    let Some(probed) = probed else {
        return Ok(());
    };
    let said = probed.stderr.to_lowercase();
    let fix = format!(
        "Build the image with the `heph-hook` of release v{VERSION} for its architecture ({found}) at {IMAGE_PATH}, root-owned and executable (see docs/isolation.md, The worker image)"
    );
    if probed.code == Some(0) {
        return match version_of(probed.stdout.trim()) {
            Some(version) if version == VERSION => Ok(()),
            Some(version) => Err(format!(
                "the command check in the worker image {image} at {IMAGE_PATH} is version {version}, and this executor is version {VERSION}; they must be the same release. {fix}."
            )),
            None => Err(format!(
                "the program at {IMAGE_PATH} in the worker image {image} did not report a version of the command check (it printed {:?}). {fix}.",
                probed.stdout.trim()
            )),
        };
    }
    let why = if said.contains("exec format error") || said.contains("platform") {
        format!(
            "it is built for another CPU architecture: the image is {found} and this executor runs on {}",
            host_architecture()
        )
    } else if said.contains("permission denied") || probed.code == Some(126) {
        "it is not executable by the run's user".to_owned()
    } else if said.contains("no such file")
        || said.contains("not found")
        || probed.code == Some(127)
    {
        "there is no such file".to_owned()
    } else {
        format!(
            "it ended with {:?}: {}",
            probed.code,
            probed.stderr.trim().chars().take(200).collect::<String>()
        )
    };
    Err(format!(
        "the worker image {image} cannot run its command check at {IMAGE_PATH}: {why}. {fix}."
    ))
}
