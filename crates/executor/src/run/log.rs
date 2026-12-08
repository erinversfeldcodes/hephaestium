//! What the executor says about itself, and the values it keeps out of it.

use crate::redact::Redactor;
use crate::secrets::Secrets;

/// Where what a command says about itself goes: standard error, because
/// standard output carries only events.
///
/// What it says has the value of every secret taken out, once [`keep_out_of_the_log`] has
/// said which they are.
pub fn say(message: &str) {
    eprintln!("{}", for_the_log(message));
}

static LOGGED: std::sync::OnceLock<Redactor> = std::sync::OnceLock::new();

/// Take the value of every secret `secrets` holds out of everything [`say`] writes from now on.
/// Called once, before anything is run; a second call changes nothing.
pub fn keep_out_of_the_log(secrets: &Secrets) {
    let _ = LOGGED.set(secrets.redactor());
}

/// `message` as the executor's own log says it.
#[must_use]
pub fn for_the_log(message: &str) -> String {
    LOGGED
        .get()
        .map_or_else(|| message.to_owned(), |redactor| redactor.text(message))
}
