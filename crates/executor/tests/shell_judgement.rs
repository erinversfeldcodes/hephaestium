//! A shell command is judged by what it runs and not by how it starts: a refused command run
//! through a wrapper, a shell, a path, a pipe or a list is still that command, and a command that
//! cannot be read safely is refused with what to do instead. An allowed command in the same forms
//! is allowed.

use executor::shell::judge;

fn refused() -> Vec<String> {
    [
        "pkill",
        "killall",
        "yes",
        "stress",
        "stress-ng",
        "while true",
        "while :",
        "until false",
    ]
    .map(str::to_owned)
    .to_vec()
}

fn is_refused(command: &str) -> bool {
    judge(command, &refused()).is_err()
}

fn reason(command: &str) -> String {
    judge(command, &refused()).expect_err(command).reason
}

/// Each form, with the command put where `{}` is (`{q}` is it in single quotes).
const FORMS: [&str; 30] = [
    "{}",
    "  {}",
    "\t{}",
    "{} > /dev/null",
    "{};",
    "sh -c {q}",
    "bash -lc {q}",
    "sh -c '{} | head -c 10'",
    "env {}",
    "env -i FOO=1 {}",
    "env -u HOME {}",
    "FOO=1 {}",
    "timeout 5 {}",
    "timeout -k 2 -s KILL 5 {}",
    "time {}",
    "nohup {} &",
    "nice -n 5 {}",
    "stdbuf -oL {}",
    "command {}",
    "xargs {}",
    "echo x | xargs -I[] {}",
    "true && {}",
    "false || {}",
    "ls; {}",
    "({})",
    "( {}; )",
    "echo a | {}",
    "if true; then {}; fi",
    "echo $({})",
    "echo `{}`",
];

fn form(template: &str, command: &str) -> String {
    template
        .replace("{q}", &format!("'{command}'"))
        .replace("{}", command)
}

#[test]
fn a_refused_command_is_refused_in_each_form_it_can_be_run_in() {
    for template in FORMS {
        let command = form(template, "yes");
        assert!(is_refused(&command), "{command:?} was let through");
    }
}

#[test]
fn an_allowed_command_is_allowed_in_the_same_forms() {
    for template in FORMS {
        let command = form(template, "ls -la");
        assert_eq!(judge(&command, &refused()), Ok(()), "{command:?}");
    }
}

#[test]
fn the_forms_the_ticket_names_are_refused() {
    for command in [
        "sh -c yes",
        "env yes",
        "timeout 5 yes",
        "x && yes",
        "/usr/bin/yes",
        "/bin/sh -c 'pkill -f cargo'",
        "bash -lc 'pkill -f cargo'",
        "yes|head -c 10",
        "/opt/homebrew/bin/yes",
        "'yes'",
        "y\"\"es",
        "\\yes",
    ] {
        assert!(is_refused(command), "{command:?}");
    }
}

#[test]
fn a_command_that_only_starts_with_the_letters_of_a_refused_one_or_names_it_as_data_is_allowed() {
    for command in [
        "pkillx --not-it",
        "yesterday",
        "stressed",
        "killall2",
        "echo yes",
        "grep -r yes src",
        "git commit -m 'stop the yes loop'",
        "echo 'while true; do :; done'",
        "cat <<'EOF'\nyes\nEOF",
        "ls /usr/bin/yes",
        "command -v yes",
        "./yes",
        "cargo test -p executor",
        "sh scripts/check.sh",
        "bash -c 'echo hi' && ls",
    ] {
        assert_eq!(judge(command, &refused()), Ok(()), "{command:?}");
    }
}

#[test]
fn a_loop_that_never_ends_is_refused_however_it_is_spaced_or_joined() {
    for command in [
        "while true; do :; done",
        "while  true;do echo x;done",
        "until false; do :; done",
        "while :; do :; done",
        "sh -c 'while true; do :; done'",
        "x; while true; do :; done",
        "while yes; do :; done",
    ] {
        assert!(is_refused(command), "{command:?}");
    }
}

#[test]
fn a_command_is_read_inside_a_substitution_a_find_and_an_eval() {
    for command in [
        "echo \"$(yes)\"",
        "echo ${x:-$(yes)}",
        "find . -name x -exec yes {} \\;",
        "find . -execdir /usr/bin/yes {} +",
        "eval yes",
        "eval 'ls && yes'",
        "sudo -u root yes",
        "sh <<EOF\nyes\nEOF",
        "cat <<EOF\n$(yes)\nEOF",
    ] {
        assert!(is_refused(command), "{command:?}");
    }
}

#[test]
fn a_command_that_cannot_be_read_safely_is_refused_with_what_to_run_instead() {
    for (command, says) in [
        ("echo 'unbalanced", "quote"),
        ("echo \"unbalanced", "quote"),
        ("echo $(unbalanced", "unclosed"),
        ("cat <<EOF\nno end", "here-document"),
        ("diff <(ls a) <(ls b)", "process substitution"),
        ("echo x | sh", "pipe"),
        ("$cmd arg", "name"),
        ("$(echo yes)", "name"),
        ("y*s", "name"),
        ("env -Z yes", "option"),
        ("timeout yes", "duration"),
    ] {
        let said = reason(command);
        assert!(said.contains(says), "{command:?}: {said}");
        assert!(
            said.contains("instead") || said.contains("write"),
            "{command:?} says nothing to run instead: {said}"
        );
    }
}

#[test]
fn a_refusal_names_the_command_and_what_to_run_in_its_place() {
    let said = reason("sh -c yes");
    assert!(said.contains("`yes`"), "{said}");
    assert!(said.contains("instead"), "{said}");
}

#[test]
fn a_command_nested_past_what_is_read_is_refused() {
    let mut command = "yes".to_owned();
    for _ in 0..12 {
        command = format!("sh -c '{}'", command.replace('\'', "'\\''"));
    }
    assert!(is_refused(&command));
}
