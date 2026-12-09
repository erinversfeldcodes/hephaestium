//! Reading a shell command the way a shell would, to say whether it runs a command that is
//! refused.
//!
//! A deny rule is a prefix rule: it matches the start of the text of a command. A refused command
//! run through another (`sh -c yes`, `env yes`, `timeout 5 yes`, `x && yes`, `/usr/bin/yes`) does
//! not start with its name, and the rule does not see it. Here the command is split into the
//! commands it runs: lists and pipes are taken apart, the wrappers that only run another command
//! are removed with their options, a shell given a script is opened, a path in a system directory
//! is read as the bare name, and what is quoted or escaped is read as the shell reads it. A command
//! that cannot be read safely (an unclosed quote, a here-document with no end, a process
//! substitution, a command whose name the shell builds) is refused, with what to write instead.
//!
//! What it does not see is what a program runs on its own: a script, a `make` recipe, an
//! interpreter's own code.

/// Why a command is not let through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub reason: String,
}

/// How many levels of a shell inside a shell (and of substitutions inside them) are read.
const DEEPEST: usize = 8;

/// Whether the command runs none of `refused`, each a command name or the first words of one
/// (`while true`).
///
/// # Errors
///
/// The reason it is refused: it runs one that is, or it cannot be read safely.
pub fn judge(command: &str, refused: &[String]) -> Result<(), Refusal> {
    let entries: Vec<Vec<&str>> = refused
        .iter()
        .map(|entry| entry.split_whitespace().collect())
        .filter(|words: &Vec<&str>| !words.is_empty())
        .collect();
    script(command, &entries, 0).map_err(Stop::into_refusal)
}

/// Why reading stopped.
enum Stop {
    /// A command that is refused is run.
    Refused { entry: String, seen: String },
    /// The command cannot be read safely.
    Unreadable(String),
}

impl Stop {
    fn into_refusal(self) -> Refusal {
        let reason = match self {
            Self::Refused { entry, seen } => format!(
                "`{entry}` is on this run's deny list, and this command runs it (as `{seen}`), however it is written or wrapped. Run something that is not on the list instead: the instructions say what to use for load and for stopping a process."
            ),
            Self::Unreadable(why) => why,
        };
        Refusal { reason }
    }
}

fn unreadable(why: &str) -> Stop {
    Stop::Unreadable(format!(
        "the command cannot be read safely, so it was not run: {why}."
    ))
}

type Entries<'a> = [Vec<&'a str>];

/// One word of a command, as the shell reads it once quotes and escapes are taken off.
#[derive(Debug, Clone, Default)]
struct Word {
    text: String,
    /// The shell makes the word from something other than its text: a variable, a substitution,
    /// a pattern, a brace list.
    dynamic: bool,
}

/// What stands between two separators: the words of one command, and the text fed to it.
#[derive(Debug, Default)]
struct Segment {
    words: Vec<Word>,
    /// Which here-document bodies are fed to it.
    heredocs: Vec<usize>,
    /// The words fed to it as here-strings.
    herestrings: Vec<String>,
}

struct Parsed {
    segments: Vec<Segment>,
    bodies: Vec<String>,
    /// The text of each substitution (`$(...)`, backticks) found anywhere.
    substitutions: Vec<String>,
}

fn script(source: &str, refused: &Entries, depth: usize) -> Result<(), Stop> {
    if depth > DEEPEST {
        return Err(unreadable(&format!(
            "it is nested more than {DEEPEST} levels deep; write it flatter instead, each command on its own"
        )));
    }
    let parsed = tokenize(source)?;
    for inner in &parsed.substitutions {
        script(inner, refused, depth + 1)?;
    }
    for segment in &parsed.segments {
        command(&segment.words, segment, &parsed.bodies, refused, depth)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Reading the text
// ---------------------------------------------------------------------------------------------

/// What the next word is for, when an operator said so.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Wants {
    /// An ordinary word.
    Word,
    /// The target of a redirection, which is not a word of the command.
    Target,
    /// The end word of a here-document.
    Delimiter { strip_tabs: bool },
    /// The text of a here-string.
    String,
}

struct Pending {
    id: usize,
    end: String,
    quoted: bool,
    strip_tabs: bool,
}

struct Reader {
    chars: Vec<char>,
    at: usize,
    segments: Vec<Segment>,
    open: Segment,
    word: Word,
    started: bool,
    quoted: bool,
    brace: bool,
    wants: Wants,
    pending: Vec<Pending>,
    bodies: Vec<String>,
    substitutions: Vec<String>,
}

fn tokenize(source: &str) -> Result<Parsed, Stop> {
    let mut reader = Reader {
        chars: source.chars().collect(),
        at: 0,
        segments: Vec::new(),
        open: Segment::default(),
        word: Word::default(),
        started: false,
        quoted: false,
        brace: false,
        wants: Wants::Word,
        pending: Vec::new(),
        bodies: Vec::new(),
        substitutions: Vec::new(),
    };
    reader.read()?;
    Ok(Parsed {
        segments: reader.segments,
        bodies: reader.bodies,
        substitutions: reader.substitutions,
    })
}

impl Reader {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.at + ahead).copied()
    }

    fn push(&mut self, c: char) {
        self.word.text.push(c);
        self.started = true;
    }

    fn flush(&mut self) {
        if !self.started {
            return;
        }
        let word = std::mem::take(&mut self.word);
        let quoted = self.quoted;
        self.started = false;
        self.quoted = false;
        self.brace = false;
        match std::mem::replace(&mut self.wants, Wants::Word) {
            Wants::Word => {
                // A number before a redirection (`2>&1`) is the descriptor and not a word.
                if !word.text.is_empty()
                    && !quoted
                    && word.text.chars().all(|c| c.is_ascii_digit())
                    && matches!(self.peek(0), Some('<' | '>'))
                {
                    return;
                }
                self.open.words.push(word);
            }
            Wants::Target => {}
            Wants::Delimiter { strip_tabs } => {
                let id = self.bodies.len();
                self.bodies.push(String::new());
                self.open.heredocs.push(id);
                self.pending.push(Pending {
                    id,
                    end: word.text,
                    quoted,
                    strip_tabs,
                });
            }
            Wants::String => self.open.herestrings.push(word.text),
        }
    }

    fn separate(&mut self) {
        self.flush();
        self.wants = Wants::Word;
        let segment = std::mem::take(&mut self.open);
        self.segments.push(segment);
    }

    fn read(&mut self) -> Result<(), Stop> {
        while let Some(c) = self.peek(0) {
            self.at += 1;
            match c {
                '\\' => match self.peek(0) {
                    Some('\n') => self.at += 1,
                    Some(next) => {
                        self.at += 1;
                        self.quoted = true;
                        self.push(next);
                    }
                    None => self.push('\\'),
                },
                '\'' => self.single()?,
                '"' => self.double()?,
                '$' => self.dollar(false)?,
                '`' => self.backtick()?,
                ' ' | '\t' | '\r' => self.flush(),
                '\n' => {
                    self.separate();
                    self.bodies_after_line()?;
                }
                ';' => {
                    self.separate();
                }
                '(' | ')' => self.separate(),
                '|' => {
                    if matches!(self.peek(0), Some('|' | '&')) {
                        self.at += 1;
                    }
                    self.separate();
                }
                '&' => {
                    if self.peek(0) == Some('>') {
                        self.flush();
                        self.at += 1;
                        if self.peek(0) == Some('>') {
                            self.at += 1;
                        }
                        self.wants = Wants::Target;
                    } else {
                        if self.peek(0) == Some('&') {
                            self.at += 1;
                        }
                        self.separate();
                    }
                }
                '<' | '>' => self.redirect(c)?,
                '#' if !self.started => {
                    while self.peek(0).is_some_and(|c| c != '\n') {
                        self.at += 1;
                    }
                }
                '*' | '?' | '[' => {
                    self.word.dynamic = true;
                    self.push(c);
                }
                '~' if !self.started => {
                    self.word.dynamic = true;
                    self.push(c);
                }
                '{' => {
                    self.brace = true;
                    self.push(c);
                }
                ',' if self.brace => {
                    self.word.dynamic = true;
                    self.push(c);
                }
                '.' if self.brace && self.peek(0) == Some('.') => {
                    self.word.dynamic = true;
                    self.push(c);
                }
                _ => self.push(c),
            }
        }
        if !self.pending.is_empty() {
            return Err(unreadable(
                "it has a here-document that it cannot follow (its end word is never on a line of its own); write the end word on a line of its own, or put the text in a file and read that instead",
            ));
        }
        self.separate();
        Ok(())
    }

    fn single(&mut self) -> Result<(), Stop> {
        self.quoted = true;
        self.started = true;
        loop {
            match self.peek(0) {
                None => return Err(unclosed_quote()),
                Some('\'') => {
                    self.at += 1;
                    return Ok(());
                }
                Some(c) => {
                    self.at += 1;
                    self.word.text.push(c);
                }
            }
        }
    }

    fn double(&mut self) -> Result<(), Stop> {
        self.quoted = true;
        self.started = true;
        loop {
            let Some(c) = self.peek(0) else {
                return Err(unclosed_quote());
            };
            self.at += 1;
            match c {
                '"' => return Ok(()),
                '\\' => match self.peek(0) {
                    Some(next @ ('$' | '`' | '"' | '\\')) => {
                        self.at += 1;
                        self.word.text.push(next);
                    }
                    Some('\n') => self.at += 1,
                    _ => self.word.text.push('\\'),
                },
                '$' => self.dollar(true)?,
                '`' => self.backtick()?,
                _ => self.word.text.push(c),
            }
        }
    }

    /// A `$`: a substitution, an expansion, or a plain character.
    fn dollar(&mut self, _quoted: bool) -> Result<(), Stop> {
        self.started = true;
        match self.peek(0) {
            Some('(') => {
                let (body, end) =
                    balanced(&self.chars, self.at, '(', ')').ok_or_else(unclosed_substitution)?;
                let arithmetic = self.peek(1) == Some('(');
                self.word.text.push_str("$(");
                self.word.text.push_str(&body);
                self.word.text.push(')');
                self.word.dynamic = true;
                self.at = end;
                if arithmetic {
                    substitutions_in(&body, &mut self.substitutions)?;
                } else {
                    self.substitutions.push(body);
                }
            }
            Some('{') => {
                let (body, end) =
                    balanced(&self.chars, self.at, '{', '}').ok_or_else(unclosed_substitution)?;
                self.word.text.push_str("${");
                self.word.text.push_str(&body);
                self.word.text.push('}');
                self.word.dynamic = true;
                self.at = end;
                substitutions_in(&body, &mut self.substitutions)?;
            }
            Some(next) if next.is_alphanumeric() || "_@*#?$!-".contains(next) => {
                self.word.dynamic = true;
                self.word.text.push('$');
            }
            Some('\'' | '"') => {
                self.word.dynamic = true;
                self.word.text.push('$');
            }
            _ => self.word.text.push('$'),
        }
        Ok(())
    }

    fn backtick(&mut self) -> Result<(), Stop> {
        self.started = true;
        let mut body = String::new();
        loop {
            let Some(c) = self.peek(0) else {
                return Err(unclosed_substitution());
            };
            self.at += 1;
            match c {
                '`' => break,
                '\\' => match self.peek(0) {
                    Some(next @ ('`' | '\\' | '$')) => {
                        self.at += 1;
                        body.push(next);
                    }
                    _ => body.push('\\'),
                },
                _ => body.push(c),
            }
        }
        self.word.text.push('`');
        self.word.text.push_str(&body);
        self.word.text.push('`');
        self.word.dynamic = true;
        self.substitutions.push(body);
        Ok(())
    }

    fn redirect(&mut self, first: char) -> Result<(), Stop> {
        self.flush();
        if self.peek(0) == Some('(') {
            return Err(unreadable(
                "it uses process substitution (`<(...)` or `>(...)`), which it cannot follow; write the output to a file and use the file instead",
            ));
        }
        if first == '<' && self.peek(0) == Some('<') {
            self.at += 1;
            if self.peek(0) == Some('<') {
                self.at += 1;
                self.wants = Wants::String;
            } else {
                let strip_tabs = self.peek(0) == Some('-');
                if strip_tabs {
                    self.at += 1;
                }
                self.wants = Wants::Delimiter { strip_tabs };
            }
            return Ok(());
        }
        // `>>`, `>&`, `>|`, `<&`, `<>`.
        if matches!(self.peek(0), Some('>' | '&' | '|')) {
            self.at += 1;
        }
        if self.peek(0) == Some('(') {
            return Err(unreadable(
                "it uses process substitution (`<(...)` or `>(...)`), which it cannot follow; write the output to a file and use the file instead",
            ));
        }
        self.wants = Wants::Target;
        Ok(())
    }

    /// After a newline: the bodies of the here-documents the line asked for.
    fn bodies_after_line(&mut self) -> Result<(), Stop> {
        let pending = std::mem::take(&mut self.pending);
        for here in pending {
            let mut body = String::new();
            loop {
                if self.at >= self.chars.len() {
                    return Err(unreadable(
                        "it has a here-document that it cannot follow (its end word is never on a line of its own); write the end word on a line of its own, or put the text in a file and read that instead",
                    ));
                }
                let mut line = String::new();
                while let Some(c) = self.peek(0) {
                    self.at += 1;
                    if c == '\n' {
                        break;
                    }
                    line.push(c);
                }
                let compared = if here.strip_tabs {
                    line.trim_start_matches('\t')
                } else {
                    line.as_str()
                };
                if compared == here.end {
                    break;
                }
                body.push_str(compared);
                body.push('\n');
            }
            // An end word that is not quoted lets the shell expand what the body holds.
            if !here.quoted {
                substitutions_in(&body, &mut self.substitutions)?;
            }
            self.bodies[here.id] = body;
        }
        Ok(())
    }
}

fn unclosed_quote() -> Stop {
    unreadable("it has an unclosed quote; write it with every quote closed instead")
}

fn unclosed_substitution() -> Stop {
    unreadable(
        "it has an unclosed `$(`, `${` or backtick; write it with each one closed, or run each part on its own instead",
    )
}

/// The text between `open` at `from - 1`... that is, the text after the opening bracket at
/// `chars[from]`, up to its matching close, and where reading goes on after it.
fn balanced(chars: &[char], from: usize, open: char, close: char) -> Option<(String, usize)> {
    let mut depth = 0usize;
    let mut at = from;
    let mut body = String::new();
    while let Some(&c) = chars.get(at) {
        at += 1;
        match c {
            '\\' => {
                body.push(c);
                if let Some(&next) = chars.get(at) {
                    body.push(next);
                    at += 1;
                }
                continue;
            }
            '\'' => {
                body.push(c);
                while let Some(&q) = chars.get(at) {
                    at += 1;
                    body.push(q);
                    if q == '\'' {
                        break;
                    }
                }
                continue;
            }
            '"' => {
                body.push(c);
                while let Some(&q) = chars.get(at) {
                    at += 1;
                    body.push(q);
                    if q == '\\' {
                        if let Some(&e) = chars.get(at) {
                            body.push(e);
                            at += 1;
                        }
                    } else if q == '"' {
                        break;
                    }
                }
                continue;
            }
            _ => {}
        }
        if c == open {
            depth += 1;
            if depth == 1 {
                continue;
            }
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return Some((body, at));
            }
        }
        body.push(c);
    }
    None
}

/// Every `$(...)` and backtick substitution in text the shell expands, which is the body of a
/// here-document or of a `${...}`, whatever quotes are in it.
fn substitutions_in(text: &str, found: &mut Vec<String>) -> Result<(), Stop> {
    let chars: Vec<char> = text.chars().collect();
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        at += 1;
        match c {
            '\\' => at += 1,
            '$' if chars.get(at) == Some(&'(') => {
                let (body, end) =
                    balanced(&chars, at, '(', ')').ok_or_else(unclosed_substitution)?;
                found.push(body);
                at = end;
            }
            '`' => {
                let close = chars[at..]
                    .iter()
                    .position(|&c| c == '`')
                    .ok_or_else(unclosed_substitution)?;
                found.push(chars[at..at + close].iter().collect());
                at += close + 1;
            }
            _ => {}
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Judging a command
// ---------------------------------------------------------------------------------------------

/// The directories of the system's programs, whose path is read as the bare name.
const SYSTEM_DIRECTORIES: [&str; 10] = [
    "/bin",
    "/sbin",
    "/usr/bin",
    "/usr/sbin",
    "/usr/local/bin",
    "/usr/local/sbin",
    "/opt/homebrew/bin",
    "/opt/homebrew/sbin",
    "/usr/games",
    "/run/current-system/sw/bin",
];

/// The name of a program, with the directory taken off where it is the system's.
fn bare(path: &str) -> &str {
    let Some((directory, name)) = path.rsplit_once('/') else {
        return path;
    };
    let system = SYSTEM_DIRECTORIES.contains(&directory)
        || (directory.starts_with("/nix/store/") && directory.ends_with("/bin"));
    if system { name } else { path }
}

/// Words that begin a command without being its name.
const RESERVED: [&str; 9] = ["!", "{", "}", "then", "do", "else", "elif", "if", "while"];

/// The shells, which run the script they are given.
const SHELLS: [&str; 7] = ["sh", "bash", "dash", "zsh", "ksh", "ash", "fish"];

/// How a wrapper takes its options.
struct Wrapper {
    name: &'static str,
    short_flags: &'static str,
    /// Short options that take the next word (or the rest of their own).
    short_with_value: &'static str,
    /// Short options whose value, if any, is the rest of their own word.
    short_attached: &'static str,
    long_flags: &'static [&'static str],
    long_with_value: &'static [&'static str],
    /// Words `NAME=value` come before the command.
    assignments: bool,
    /// A duration comes before the command.
    duration: bool,
    /// `-5` is an option.
    number: bool,
    /// A short option whose value is itself a command to read.
    command_option: &'static str,
}

const NONE: &[&str] = &[];

const fn wrapper(name: &'static str) -> Wrapper {
    Wrapper {
        name,
        short_flags: "",
        short_with_value: "",
        short_attached: "",
        long_flags: NONE,
        long_with_value: NONE,
        assignments: false,
        duration: false,
        number: false,
        command_option: "",
    }
}

const WRAPPERS: [Wrapper; 15] = [
    Wrapper {
        short_flags: "apvVq",
        short_with_value: "fo",
        long_flags: &["portability", "verbose", "append", "quiet"],
        long_with_value: &["format", "output"],
        ..wrapper("time")
    },
    Wrapper {
        short_flags: "i0v",
        short_with_value: "uCS",
        long_flags: &["ignore-environment", "null", "debug"],
        long_with_value: &["unset", "chdir", "split-string"],
        assignments: true,
        command_option: "S",
        ..wrapper("env")
    },
    Wrapper {
        short_flags: "v",
        short_with_value: "ks",
        long_flags: &["foreground", "preserve-status", "verbose"],
        long_with_value: &["kill-after", "signal"],
        duration: true,
        ..wrapper("timeout")
    },
    wrapper("nohup"),
    Wrapper {
        short_with_value: "n",
        long_with_value: &["adjustment"],
        number: true,
        ..wrapper("nice")
    },
    Wrapper {
        short_flags: "t",
        short_with_value: "cn",
        long_flags: &["ignore"],
        long_with_value: &["class", "classdata"],
        ..wrapper("ionice")
    },
    Wrapper {
        short_with_value: "ioe",
        long_with_value: &["input", "output", "error"],
        ..wrapper("stdbuf")
    },
    Wrapper {
        short_flags: "p",
        ..wrapper("command")
    },
    wrapper("builtin"),
    Wrapper {
        short_flags: "cl",
        short_with_value: "a",
        ..wrapper("exec")
    },
    Wrapper {
        short_flags: "cfw",
        long_flags: &["ctty", "fork", "wait"],
        ..wrapper("setsid")
    },
    Wrapper {
        short_flags: "bEHnSsiAPkK",
        short_with_value: "ughprCDtTUR",
        long_flags: &[
            "background",
            "preserve-env",
            "login",
            "shell",
            "non-interactive",
        ],
        long_with_value: &["user", "group", "host", "prompt", "chdir"],
        assignments: true,
        ..wrapper("sudo")
    },
    Wrapper {
        short_flags: "nLs",
        short_with_value: "uC",
        ..wrapper("doas")
    },
    Wrapper {
        short_flags: "0oprtxV",
        short_with_value: "IEnPLsdaR",
        short_attached: "iel",
        long_flags: &[
            "null",
            "no-run-if-empty",
            "verbose",
            "exit",
            "interactive",
            "open-tty",
            "show-limits",
            "process-slot-var",
        ],
        long_with_value: &[
            "arg-file",
            "delimiter",
            "max-args",
            "max-procs",
            "max-lines",
            "max-chars",
            "eof",
            "replace",
        ],
        ..wrapper("xargs")
    },
    Wrapper {
        short_flags: "bcdeghpqtvxC",
        short_with_value: "n",
        long_flags: &[
            "beep",
            "color",
            "differences",
            "errexit",
            "chgexit",
            "exec",
            "precise",
            "no-title",
        ],
        long_with_value: &["interval"],
        ..wrapper("watch")
    },
];

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && !name.starts_with(|c: char| c.is_ascii_digit())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

fn seen(words: &[Word]) -> String {
    let text = words
        .iter()
        .map(|word| word.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    text.chars().take(80).collect()
}

fn matches_entry(words: &[Word], entry: &[&str]) -> bool {
    entry.len() <= words.len()
        && entry.iter().enumerate().all(|(at, wanted)| {
            if at == 0 {
                !words[0].dynamic && bare(&words[0].text) == *wanted
            } else {
                words[at].text == *wanted
            }
        })
}

/// Judge the command that `words` is, with `context` for what is fed to it.
fn command(
    words: &[Word],
    context: &Segment,
    bodies: &[String],
    refused: &Entries,
    depth: usize,
) -> Result<(), Stop> {
    let mut words = words;
    loop {
        while words.first().is_some_and(|w| is_assignment(&w.text)) {
            words = &words[1..];
        }
        let Some(first) = words.first() else {
            return Ok(());
        };
        if let Some(entry) = refused.iter().find(|entry| matches_entry(words, entry)) {
            return Err(Stop::Refused {
                entry: entry.join(" "),
                seen: seen(words),
            });
        }
        if first.dynamic {
            return name_built_by_the_shell(first, refused);
        }
        let name = bare(&first.text);
        if RESERVED.contains(&name) {
            words = &words[1..];
            continue;
        }
        if name == "eval" {
            let joined = words[1..]
                .iter()
                .map(|w| w.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            return script(&joined, refused, depth + 1);
        }
        if SHELLS.contains(&name) {
            return open_shell(words, context, bodies, refused, depth);
        }
        if name == "find" {
            return find(words, context, bodies, refused, depth);
        }
        if name == "command"
            && words
                .get(1)
                .is_some_and(|w| w.text == "-v" || w.text == "-V")
        {
            return Ok(());
        }
        if let Some(wrapper) = WRAPPERS.iter().find(|w| w.name == name) {
            words = strip(wrapper, words, refused, depth)?;
            continue;
        }
        return Ok(());
    }
}

/// A command whose name the shell makes is read only where it is plainly a path to a program that
/// is not one the reader opens.
fn name_built_by_the_shell(word: &Word, refused: &Entries) -> Result<(), Stop> {
    let instead = unreadable(&format!(
        "the name of the command to run (`{}`) is built by the shell; write the command's name instead",
        word.text.chars().take(60).collect::<String>()
    ));
    let Some((_, base)) = word.text.rsplit_once('/') else {
        return Err(instead);
    };
    let built = base.is_empty() || base.contains(['$', '`', '*', '?', '[', '{', '~']);
    let opened = SHELLS.contains(&base)
        || base == "eval"
        || base == "find"
        || WRAPPERS.iter().any(|w| w.name == base)
        || refused.iter().any(|entry| entry[0] == base);
    if built || opened {
        Err(instead)
    } else {
        Ok(())
    }
}

/// The command a wrapper runs, with the wrapper and its options taken off.
fn strip<'a>(
    wrapper: &Wrapper,
    words: &'a [Word],
    refused: &Entries,
    depth: usize,
) -> Result<&'a [Word], Stop> {
    let option = |text: &str| {
        unreadable(&format!(
            "`{} {text}` has an option that is not known here, so it cannot be told where the wrapped command starts; write the command without the wrapper's option instead",
            wrapper.name
        ))
    };
    let mut at = 1;
    while let Some(word) = words.get(at) {
        let text = word.text.as_str();
        if text == "--" {
            at += 1;
            break;
        }
        if wrapper.assignments && is_assignment(text) {
            at += 1;
            continue;
        }
        if let Some(long) = text.strip_prefix("--") {
            if expands(text) {
                return Err(option(text));
            }
            let (name, has_value) = long
                .split_once('=')
                .map_or((long, false), |(name, _)| (name, true));
            if wrapper.long_with_value.contains(&name) {
                at += if has_value { 1 } else { 2 };
            } else if wrapper.long_flags.contains(&name) || (has_value && name == "replace") {
                at += 1;
            } else {
                return Err(option(text));
            }
            continue;
        }
        if text.len() > 1 && text.starts_with('-') {
            if expands(text) {
                return Err(option(text));
            }
            at += short_options(wrapper, words, at, refused, depth).ok_or_else(|| option(text))?;
            continue;
        }
        break;
    }
    if wrapper.duration {
        let Some(duration) = words.get(at) else {
            return Ok(&[]);
        };
        if !duration.dynamic && !is_duration(&duration.text) {
            return Err(unreadable(&format!(
                "`{}` needs a duration before its command (`{} 5 cmd`) and was given `{}`, so it cannot be told where the command starts; write the duration first instead",
                wrapper.name, wrapper.name, duration.text
            )));
        }
        at += 1;
    }
    Ok(words.get(at..).unwrap_or(&[]))
}

/// How many words one cluster of short options takes, or nothing where an option is not one the
/// wrapper has.
fn short_options(
    wrapper: &Wrapper,
    words: &[Word],
    at: usize,
    refused: &Entries,
    depth: usize,
) -> Option<usize> {
    let text = &words[at].text;
    let letters: Vec<char> = text.chars().skip(1).collect();
    for (index, letter) in letters.iter().enumerate() {
        let rest: String = letters[index + 1..].iter().collect();
        if wrapper.number && letter.is_ascii_digit() {
            continue;
        }
        if wrapper.short_attached.contains(*letter) {
            return Some(1);
        }
        if wrapper.short_with_value.contains(*letter) {
            let value = if rest.is_empty() {
                words.get(at + 1)?.text.clone()
            } else {
                rest
            };
            // The value of this option is a command line of its own.
            if wrapper.command_option.contains(*letter)
                && script(&value, refused, depth + 1).is_err()
            {
                return None;
            }
            return Some(if letters[index + 1..].is_empty() {
                2
            } else {
                1
            });
        }
        if !wrapper.short_flags.contains(*letter) {
            return None;
        }
    }
    Some(1)
}

/// Whether the shell makes the text from a variable or a substitution, which is not known.
fn expands(text: &str) -> bool {
    text.contains(['$', '`'])
}

fn is_duration(text: &str) -> bool {
    let number = text.trim_end_matches(['s', 'm', 'h', 'd']);
    !number.is_empty()
        && number.chars().all(|c| c.is_ascii_digit() || c == '.')
        && number.chars().filter(|&c| c == '.').count() <= 1
}

/// A shell: the script it is given by `-c`, or what is fed to it.
fn open_shell(
    words: &[Word],
    context: &Segment,
    bodies: &[String],
    refused: &Entries,
    depth: usize,
) -> Result<(), Stop> {
    let name = bare(&words[0].text);
    let option = |text: &str| {
        unreadable(&format!(
            "`{name} {text}` has an option that is not known here, so what it runs cannot be read; write the commands out, or use `{name} -c '...'` instead"
        ))
    };
    let mut at = 1;
    let mut command_line = false;
    let mut from_input = false;
    while let Some(word) = words.get(at) {
        let text = word.text.as_str();
        if text == "--" {
            at += 1;
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            if matches!(
                long,
                "login" | "norc" | "noprofile" | "posix" | "restricted" | "verbose" | "noediting"
            ) {
                at += 1;
            } else if matches!(long, "rcfile" | "init-file") {
                at += 2;
            } else {
                return Err(option(text));
            }
            continue;
        }
        if text.len() > 1 && (text.starts_with('-') || text.starts_with('+')) {
            let mut takes = 0;
            for letter in text.chars().skip(1) {
                match letter {
                    'c' => command_line = true,
                    's' => from_input = true,
                    'o' | 'O' => takes += 1,
                    letter if "abefhiklmnptuvxBCEHPTr".contains(letter) => {}
                    _ => return Err(option(text)),
                }
            }
            at += 1 + takes;
            continue;
        }
        break;
    }
    if command_line {
        if let Some(line) = words.get(at) {
            script(&line.text, refused, depth + 1)?;
        }
        return Ok(());
    }
    if words.get(at).is_some() && !from_input {
        // A script in a file: what it runs is not on the line.
        return Ok(());
    }
    if context.heredocs.is_empty() && context.herestrings.is_empty() {
        return Err(unreadable(&format!(
            "`{name}` reads its commands from a pipe or a terminal, which it cannot follow; write the commands as `{name} -c '...'`, or put them in a file and run the file instead"
        )));
    }
    for id in &context.heredocs {
        script(&bodies[*id], refused, depth + 1)?;
    }
    for text in &context.herestrings {
        script(text, refused, depth + 1)?;
    }
    Ok(())
}

/// What `find` runs with `-exec` and its kin.
fn find(
    words: &[Word],
    context: &Segment,
    bodies: &[String],
    refused: &Entries,
    depth: usize,
) -> Result<(), Stop> {
    let mut at = 1;
    while let Some(word) = words.get(at) {
        at += 1;
        if matches!(word.text.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir") {
            let end = words[at..]
                .iter()
                .position(|w| w.text == ";" || w.text == "+")
                .map_or(words.len(), |position| at + position);
            command(&words[at..end], context, bodies, refused, depth)?;
            at = end;
        }
    }
    Ok(())
}
