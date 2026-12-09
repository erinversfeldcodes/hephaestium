//! Reading a repository's settings and rulesets from GitHub.
//!
//! GitHub is reached by running `gh api`, so the credentials are the ones `gh`
//! already has and this tool never holds one. Everything here is a read except
//! [`write`], which only a command that was told to change things calls.

use std::path::Path;
use std::process::Command;

use contracts::repository::Repository;
use serde_json::Value;

/// What GitHub said to one read.
#[derive(Debug, Clone, PartialEq)]
pub enum Fetched {
    /// It answered. A response with no body is `Null`.
    Found(Value),
    /// It said there is no such thing, which for some settings means "off".
    NotFound,
    /// It refused or failed, with what `gh` said. The setting is unknown.
    Failed(String),
}

/// What is known of the repository's rulesets.
#[derive(Debug, Clone, PartialEq)]
pub enum Rulesets {
    /// The active branch rulesets, each as GitHub returns it by id.
    Known(Vec<Value>),
    /// They could not be read, with why.
    Unknown(String),
}

/// Everything read from GitHub for one repository.
#[derive(Debug)]
pub struct State {
    /// The repository itself.
    pub repository: Value,
    /// Whether Dependabot alerts are on: a success means on.
    pub alerts: Fetched,
    /// Dependabot security updates.
    pub security_fixes: Fetched,
    /// Code scanning's default setup.
    pub default_setup: Fetched,
    /// At least one code scanning analysis, as a list of at most one.
    pub analyses: Fetched,
    /// The active branch rulesets.
    pub rulesets: Rulesets,
}

/// Why GitHub could not be read at all.
#[derive(Debug)]
pub struct CouldNotRead(pub String);

impl std::fmt::Display for CouldNotRead {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Read one endpoint, with `gh api`.
///
/// # Errors
///
/// Returns why `gh` could not be run at all. A response that is an error, or is
/// not JSON, is a [`Fetched`] and not an error here.
pub fn get(endpoint: &str) -> Result<Fetched, CouldNotRead> {
    let output = match Command::new("gh").args(["api", endpoint]).output() {
        Ok(output) => output,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(CouldNotRead(
                "the GitHub command-line tool, gh, is not installed or not on the path".to_owned(),
            ));
        }
        Err(error) => return Err(CouldNotRead(format!("gh could not be run: {error}"))),
    };
    let said = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    if output.status.success() {
        let body = String::from_utf8_lossy(&output.stdout);
        if body.trim().is_empty() {
            return Ok(Fetched::Found(Value::Null));
        }
        return Ok(serde_json::from_str(&body).map_or_else(
            |error| Fetched::Failed(format!("{endpoint}: not JSON: {error}")),
            Fetched::Found,
        ));
    }
    if said.contains("HTTP 404") {
        return Ok(Fetched::NotFound);
    }
    Ok(Fetched::Failed(if said.is_empty() {
        format!("{endpoint}: gh failed")
    } else {
        said
    }))
}

/// Make one change to GitHub, with `gh api -X METHOD ENDPOINT`, and the body, if
/// there is one, on standard input. This is the only place a request is
/// anything but a read, and it is reached only by a command that was told to
/// change things.
///
/// # Errors
///
/// Returns why `gh` could not be run at all. A request that GitHub refuses is
/// `Ok(Err(message))`, with what `gh` said, so a caller can go on to the rest.
pub fn write(
    method: &str,
    endpoint: &str,
    body: Option<&Value>,
) -> Result<Result<(), String>, CouldNotRead> {
    Ok(write_returning(method, endpoint, body)?.map(|_| ()))
}

/// Why a ticket was not made.
#[derive(Debug)]
pub enum IssueError {
    /// `gh` could not be run at all.
    NoGh(CouldNotRead),
    /// GitHub refused it, and said why.
    Refused(String),
}

impl std::fmt::Display for IssueError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoGh(error) => write!(f, "{error}"),
            Self::Refused(why) => write!(f, "GitHub refused the ticket: {why}"),
        }
    }
}

/// Make a ticket with a title and a body and nothing else, so that it has no label and nothing
/// starts from it. Gives its address, when GitHub said one.
///
/// # Errors
///
/// Returns that `gh` could not be run, or that GitHub refused it.
pub fn create_issue(
    repository: &Repository,
    title: &str,
    body: &str,
) -> Result<Option<String>, IssueError> {
    let created = write_returning(
        "POST",
        &format!("repos/{repository}/issues"),
        Some(&serde_json::json!({ "title": title, "body": body })),
    )
    .map_err(IssueError::NoGh)?
    .map_err(IssueError::Refused)?;
    Ok(created
        .get("html_url")
        .and_then(Value::as_str)
        .map(str::to_owned))
}

/// As [`write`], and what GitHub answered, as JSON (`null` where it said nothing).
///
/// # Errors
///
/// Returns why `gh` could not be run at all; a request GitHub refuses is `Ok(Err(message))`.
pub fn write_returning(
    method: &str,
    endpoint: &str,
    body: Option<&Value>,
) -> Result<Result<Value, String>, CouldNotRead> {
    use std::io::Write as _;
    use std::process::Stdio;

    let mut command = Command::new("gh");
    command.args(["api", "-X", method, endpoint]);
    if body.is_some() {
        command.args(["--input", "-"]);
    }
    let mut child = command
        .stdin(if body.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                CouldNotRead(
                    "the GitHub command-line tool, gh, is not installed or not on the path"
                        .to_owned(),
                )
            } else {
                CouldNotRead(format!("gh could not be run: {error}"))
            }
        })?;
    if let (Some(body), Some(mut stdin)) = (body, child.stdin.take()) {
        let _ = stdin.write_all(body.to_string().as_bytes());
    }
    let output = child
        .wait_with_output()
        .map_err(|error| CouldNotRead(format!("gh could not be waited for: {error}")))?;
    if output.status.success() {
        return Ok(Ok(
            serde_json::from_slice(&output.stdout).unwrap_or(Value::Null)
        ));
    }
    let said = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    Ok(Err(if said.is_empty() {
        format!("{method} {endpoint}: gh failed")
    } else {
        said
    }))
}

/// Read what the baseline's settings and ruleset items need.
///
/// # Errors
///
/// Returns why GitHub could not be read at all: `gh` is not there, or the
/// repository itself could not be read. A setting that cannot be read is not an
/// error here: it is [`Fetched::Failed`], and the item is reported as not
/// checked.
pub fn read(repository: &Repository) -> Result<State, CouldNotRead> {
    let base = format!("repos/{repository}");

    let repo = match get(&base)? {
        Fetched::Found(value) => value,
        Fetched::NotFound => {
            return Err(CouldNotRead(format!(
                "{repository}: GitHub says there is no such repository, or it is not visible to gh"
            )));
        }
        Fetched::Failed(said) => return Err(CouldNotRead(format!("{repository}: {said}"))),
    };

    let rulesets = read_rulesets(&base)?;

    Ok(State {
        repository: repo,
        alerts: get(&format!("{base}/vulnerability-alerts"))?,
        security_fixes: get(&format!("{base}/automated-security-fixes"))?,
        default_setup: get(&format!("{base}/code-scanning/default-setup"))?,
        analyses: get(&format!("{base}/code-scanning/analyses?per_page=1"))?,
        rulesets,
    })
}

fn read_rulesets(base: &str) -> Result<Rulesets, CouldNotRead> {
    let listed = match get(&format!("{base}/rulesets"))? {
        Fetched::Found(Value::Array(listed)) => listed,
        Fetched::Found(_) => {
            return Ok(Rulesets::Unknown(
                "GitHub did not list the rulesets".to_owned(),
            ));
        }
        Fetched::NotFound => {
            return Ok(Rulesets::Unknown(
                "GitHub says the rulesets are not found, which it also says when they are not visible to gh"
                    .to_owned(),
            ));
        }
        Fetched::Failed(said) => return Ok(Rulesets::Unknown(said)),
    };

    let mut active = Vec::new();
    for summary in listed {
        if summary["enforcement"] != "active" || summary["target"] != "branch" {
            continue;
        }
        let Some(id) = summary["id"].as_u64() else {
            continue;
        };
        match get(&format!("{base}/rulesets/{id}"))? {
            Fetched::Found(detail) => active.push(detail),
            Fetched::NotFound => {
                return Ok(Rulesets::Unknown(format!("ruleset {id} could not be read")));
            }
            Fetched::Failed(said) => return Ok(Rulesets::Unknown(said)),
        }
    }
    Ok(Rulesets::Known(active))
}

/// The repository, from `--repo` if given and otherwise from the `origin` remote of the
/// repository at `root`, if that is on github.com. This is where the text is read as a
/// repository, once; everything after it carries the type.
///
/// # Errors
///
/// Returns why the repository could not be named.
pub fn repository_of(root: &Path, flag: Option<&str>) -> Result<Repository, CouldNotRead> {
    if let Some(flag) = flag {
        return flag
            .parse()
            .map_err(|_| CouldNotRead(format!("--repo '{flag}' is not OWNER/NAME")));
    }
    // Said apart from a checkout with no remote, because what to do differs: this is not run
    // from a project at all.
    if crate::git::run(root, &["rev-parse", "--git-dir"]).is_err() {
        return Err(CouldNotRead(format!(
            "{} is not inside a git repository; run this from a project's checkout, or name the repository with --repo OWNER/NAME",
            root.display()
        )));
    }
    let url = match crate::git::output(root, &["remote", "get-url", "origin"]) {
        Ok(text) => text.trim().to_owned(),
        Err(crate::git::GitError::NotRun(error)) => {
            return Err(CouldNotRead(format!(
                "git could not be run to find the remote: {error}"
            )));
        }
        Err(crate::git::GitError::Failed { .. }) => String::new(),
    };
    if url.is_empty() {
        return Err(CouldNotRead(
            "the repository has no origin remote; name it with --repo OWNER/NAME".to_owned(),
        ));
    }
    from_remote(&url).ok_or_else(|| {
        CouldNotRead(format!(
            "the origin remote '{}' is not on github.com; name the repository with --repo OWNER/NAME",
            without_credentials(&url)
        ))
    })
}

/// A remote URL as it may be said: without the user and password that some remotes carry in it.
fn without_credentials(url: &str) -> String {
    match url.split_once("://") {
        Some((scheme, rest)) => match rest.split_once('@') {
            Some((_, host)) if !rest.split('/').next().unwrap_or_default().is_empty() => {
                format!("{scheme}://{host}")
            }
            _ => url.to_owned(),
        },
        None => url.to_owned(),
    }
}

/// The repository a github.com remote URL names, as https, scp-style ssh or
/// `ssh://`.
fn from_remote(url: &str) -> Option<Repository> {
    let path = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("git@github.com:"))
        .or_else(|| url.strip_prefix("ssh://git@github.com/"))?;
    let path = path
        .strip_suffix(".git")
        .unwrap_or(path)
        .trim_end_matches('/');
    path.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repository_named_by_the_flag_is_one_every_reader_accepts() {
        let root = Path::new(".");
        for flag in ["a/b", "octocat/Hello-World", "owner/.github"] {
            assert_eq!(
                repository_of(root, Some(flag))
                    .ok()
                    .map(|named| named.to_string()),
                Some(flag.to_owned())
            );
        }
        for flag in [
            "a/b/c", "-a/b", "a_b/c", "a/..", "a/b.git", "a/b c", "nope", "",
        ] {
            let refused = repository_of(root, Some(flag)).expect_err(flag);
            assert!(refused.to_string().contains("--repo"), "{flag}: {refused}");
        }
    }

    #[test]
    fn a_remote_that_names_no_repository_github_would_have_is_not_one() {
        for url in [
            "https://github.com/-a/b",
            "https://github.com/a_b/c",
            "https://github.com/a/..",
            "git@github.com:a/b c.git",
        ] {
            assert_eq!(from_remote(url), None, "{url}");
        }
    }

    #[test]
    fn a_github_remote_names_its_repository() {
        for url in [
            "https://github.com/owner/name.git",
            "https://github.com/owner/name",
            "https://github.com/owner/name/",
            "git@github.com:owner/name.git",
            "ssh://git@github.com/owner/name.git",
        ] {
            assert_eq!(
                from_remote(url).map(|named| named.to_string()).as_deref(),
                Some("owner/name"),
                "{url}"
            );
        }
        for url in [
            "https://example.org/owner/name.git",
            "https://github.com/owner",
            "https://github.com/owner/name/extra",
            "git@gitlab.com:owner/name.git",
            // Hosts that only look like it.
            "https://notgithub.com/owner/name",
            "https://github.com.evil.example/owner/name",
            "https://example.org/github.com/owner/name",
            "git@github.com.evil.example:owner/name.git",
            "ssh://git@github.com.evil.example/owner/name.git",
            "https://user:pass@github.com/owner/name",
            "http://github.com/owner/name",
            "",
        ] {
            assert_eq!(from_remote(url), None, "{url}");
        }
    }
}
