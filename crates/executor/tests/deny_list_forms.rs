//! What the executor's reading of the run's own deny and allow lists refuses and what it does not,
//! form by form. A command is read as a shell reads it, so a refused command run through another is
//! refused; what a script or an interpreter runs on its own is not seen, and the bound that holds
//! for load is the helper's own. These tests say which forms are which, so that a form that is refused by a prefix
//! is not mistaken for one that is stopped, and so that a host in a URL is read as the page's host.

use contracts::v1alpha1::Reach;
use executor::claude_code::refusal;
use executor::stream::Layer;
use serde_json::json;

fn bash(command: &str) -> Option<Layer> {
    refusal("Bash", &json!({"command": command}), &Reach::default()).map(|(layer, _)| layer)
}

fn fetch(url: &str, named: &[&str]) -> Option<Layer> {
    let reach = Reach {
        search: true,
        fetch_domains: named.iter().map(|host| (*host).to_owned()).collect(),
        ..Reach::default()
    };
    refusal("WebFetch", &json!({"url": url}), &reach).map(|(layer, _)| layer)
}

#[test]
fn a_command_that_starts_with_a_refused_one_as_a_whole_word_is_refused() {
    for command in [
        "pkill -f cargo",
        "  pkill -f cargo",
        "\tyes",
        "yes",
        "yes > /dev/null",
        "yes;",
        "killall node",
        "while true; do :; done",
        "until false; do :; done",
        "stress-ng --cpu 4",
    ] {
        assert_eq!(bash(command), Some(Layer::Tools), "{command:?}");
    }
}

#[test]
fn a_command_that_only_starts_with_the_letters_of_a_refused_one_is_not() {
    for command in ["pkillx --not-it", "yesterday", "stressed", "killall2"] {
        assert_eq!(bash(command), None, "{command:?}");
    }
}

#[test]
fn a_refused_command_run_through_another_is_refused_as_the_command_that_runs() {
    // These all run a refused command, and none starts with it. The executor reads the command
    // as a shell would, so each is refused here as it is at the run's hook.
    for command in [
        "sh -c yes",
        "sh -c 'yes | head -c 10'",
        "env yes",
        "/usr/bin/yes",
        "true && yes",
        "ls; yes",
        "(yes)",
        "yes|head -c 10",
        "echo x | xargs -I{} yes",
        "bash -lc 'pkill -f cargo'",
        "timeout 5 yes",
    ] {
        assert_eq!(bash(command), Some(Layer::Tools), "{command:?}");
    }
}

#[test]
fn what_a_script_or_an_interpreter_runs_on_its_own_is_not_read() {
    for command in [
        "sh scripts/load.sh",
        "make load",
        "python3 -c 'import os; os.system(\"yes\")'",
    ] {
        assert_eq!(bash(command), None, "{command:?}");
    }
}

#[test]
fn a_page_is_read_by_the_host_it_is_fetched_from_and_not_by_a_name_that_appears_in_the_address() {
    let named = ["docs.rs"];
    // The named host, whatever its case, with a port, with a path or a query.
    for url in [
        "https://docs.rs/x",
        "HTTPS://Docs.RS/x",
        "https://docs.rs:8443/x?y=1#z",
        "https://user:pass@docs.rs/x",
    ] {
        assert_eq!(fetch(url, &named), None, "{url}");
    }
    // Not the named host, though its name is in the address.
    for url in [
        "https://docs.rs@evil.example/x",
        "https://docs.rs.evil.example/x",
        "https://evil.example/docs.rs",
        "https://evil.example/?u=docs.rs",
        "https://evil.example#docs.rs",
        "https://notdocs.rs/x",
        "https://docs.rs./x",
        "https://[::1]/x",
        "https://127.0.0.1/x",
        "https://xn--docs-9ua.rs/x",
        "docs.rs/x",
        "",
    ] {
        assert_eq!(fetch(url, &named), Some(Layer::Network), "{url:?}");
    }
}

#[test]
fn a_host_that_is_not_written_as_one_names_nothing() {
    // A name with a capital, a port, a trailing dot, a user, a wildcard or no dot is not a host
    // name as the allow list reads it, so no page is allowed by it, and the call is refused for
    // there being no host named.
    for entry in [
        "Docs.RS",
        "docs.rs:8443",
        "docs.rs.",
        "user@docs.rs",
        "*.docs.rs",
        "localhost",
        "docs rs",
        "https://docs.rs",
    ] {
        assert_eq!(
            fetch("https://docs.rs/x", &[entry]),
            Some(Layer::Network),
            "{entry:?} allowed a page"
        );
    }
}
