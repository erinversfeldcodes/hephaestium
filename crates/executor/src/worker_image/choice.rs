//! Which worker image a contained run uses: the repository's own, when its manifest names one, or
//! else the worker's. The image must say, in a label, which release of the base worker image it
//! was built from, and a repository's image that does not, or that says another line, is refused
//! before anything runs in it.

use crate::version::VERSION;

/// Which image a run is contained in, and why: the sentence the run's log and record say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chosen {
    pub image: String,
    /// `manifest` or `worker`.
    pub source: &'static str,
    pub why: String,
    /// What the image's base label said, empty where it carries none.
    pub base_version: String,
}

/// The major and minor version of a release, which is the line a base image must be on: before
/// 1.0 a change of minor is the one that may break what an image built on the base relies on.
fn line_of(version: &str) -> Option<(u64, u64)> {
    let numbers = version.split(['-', '+']).next()?;
    let mut parts = numbers.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
}

fn needs(release: &str) -> String {
    line_of(release).map_or_else(
        || format!("a base of version {release}"),
        |(major, minor)| format!("a base of version {major}.{minor}.x"),
    )
}

/// Whether a base image built from release `label` is one release `release` accepts: the same
/// major and minor version, any patch. The command check inside the image must still be exactly
/// this release's, which the run asks of it next.
///
/// # Errors
///
/// Why it is not.
pub fn accepts(release: &str, label: &str) -> Result<(), String> {
    match (line_of(release), line_of(label)) {
        (Some(wanted), Some(found)) if wanted == found => Ok(()),
        (Some(_), Some(_)) => Err(format!(
            "its base is version {label} and this release needs {}",
            needs(release)
        )),
        _ => Err(format!(
            "its label is {label:?}, which is not a version, and this release needs {}",
            needs(release)
        )),
    }
}

/// The image a run is contained in: the one the repository's manifest names, which wins, or else
/// the worker's own. The label of the chosen image is read before anything runs in it.
///
/// # Errors
///
/// Where the manifest's image lacks the label, carries one of another version, or cannot be
/// read: the message for the person who is asked. An image the worker was started with is never
/// refused here, only warned about.
pub fn choose(manifest_image: Option<&str>, default_image: &str) -> Result<Chosen, String> {
    choose_with(manifest_image, default_image, VERSION, |image| {
        heph::container::image_label(image, heph::container::BASE_LABEL)
    })
}

/// As [`choose`], reading labels with `read` and judging them against `release`.
///
/// # Errors
///
/// As [`choose`].
pub fn choose_with(
    manifest_image: Option<&str>,
    default_image: &str,
    release: &str,
    read: impl Fn(&str) -> Result<Option<String>, String>,
) -> Result<Chosen, String> {
    let label = heph::container::BASE_LABEL;
    let fix = format!(
        "Build the repository's image FROM the base worker image of this release (heph-worker:{release}), which carries the label, and name it in the manifest's [worker] image (see docs/worker-image.md)."
    );
    if let Some(image) = manifest_image {
        let found = read(image).map_err(|reason| {
            format!(
                "the worker image {image}, which the repository's manifest names, could not be checked for its `{label}` label: {reason}. {fix}"
            )
        })?;
        let Some(found) = found else {
            return Err(format!(
                "the worker image {image}, which the repository's manifest names, carries no `{label}` label, so it is not known to be built on the Hephaestium base worker image; this release (v{release}) needs {}. {fix}",
                needs(release)
            ));
        };
        accepts(release, &found).map_err(|reason| {
            format!(
                "the worker image {image}, which the repository's manifest names, carries `{label}`={found}, and {reason}. {fix}"
            )
        })?;
        return Ok(Chosen {
            image: image.to_owned(),
            source: "manifest",
            why: format!(
                "the repository's manifest names it ([worker] image), which wins over the worker's own image {default_image}; its `{label}` label is {found}"
            ),
            base_version: found,
        });
    }
    let (note, base_version) = match read(default_image) {
        Ok(Some(found)) => match accepts(release, &found) {
            Ok(()) => (format!("its `{label}` label is {found}"), found),
            Err(reason) => (
                format!(
                    "warning: {reason} (`{label}`={found}); the command check decides whether it runs"
                ),
                found,
            ),
        },
        Ok(None) => (
            format!(
                "warning: it carries no `{label}` label, so it is not known to be built on the base worker image; it is used as the worker was started"
            ),
            String::new(),
        ),
        Err(reason) => (
            format!("warning: its `{label}` label could not be read ({reason})"),
            String::new(),
        ),
    };
    Ok(Chosen {
        image: default_image.to_owned(),
        source: "worker",
        why: format!(
            "the repository's manifest names no worker image, so the worker's own --container image is used; {note}"
        ),
        base_version,
    })
}
