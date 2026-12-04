//! Reading the options of an `eval` command: flags that take a value, flags that stand alone and
//! the words that are neither.

use std::collections::{BTreeMap, BTreeSet};

/// What a command line held.
#[derive(Debug, Default)]
pub struct Parsed {
    values: BTreeMap<String, Vec<String>>,
    switches: BTreeSet<String>,
    pub positional: Vec<String>,
}

impl Parsed {
    /// Read `arguments`, accepting only the named flags.
    ///
    /// # Errors
    ///
    /// Returns the flag that is not known or has no value.
    pub fn read(arguments: &[&str], valued: &[&str], switches: &[&str]) -> Result<Self, String> {
        let mut parsed = Self::default();
        let mut rest = arguments.iter();
        while let Some(argument) = rest.next() {
            if let Some(name) = argument.strip_prefix("--") {
                if valued.contains(&name) {
                    let value = rest
                        .next()
                        .ok_or_else(|| format!("--{name} needs a value"))?;
                    parsed
                        .values
                        .entry(name.to_owned())
                        .or_default()
                        .push((*value).to_owned());
                } else if switches.contains(&name) {
                    parsed.switches.insert(name.to_owned());
                } else {
                    return Err(format!("unknown option --{name}"));
                }
            } else {
                parsed.positional.push((*argument).to_owned());
            }
        }
        Ok(parsed)
    }

    /// The last value given for a flag.
    #[must_use]
    pub fn one(&self, name: &str) -> Option<&str> {
        self.values
            .get(name)
            .and_then(|values| values.last())
            .map(String::as_str)
    }

    /// Every value given for a flag, in order.
    #[must_use]
    pub fn all(&self, name: &str) -> &[String] {
        self.values.get(name).map_or(&[], Vec::as_slice)
    }

    #[must_use]
    pub fn has(&self, name: &str) -> bool {
        self.switches.contains(name)
    }

    /// The value of a flag that must be given.
    ///
    /// # Errors
    ///
    /// Returns that it is missing.
    pub fn required(&self, name: &str) -> Result<&str, String> {
        self.one(name)
            .ok_or_else(|| format!("--{name} is required"))
    }

    /// A flag's value as a number.
    ///
    /// # Errors
    ///
    /// Returns that the value is not a number of the kind asked for.
    pub fn number<T: std::str::FromStr>(&self, name: &str) -> Result<Option<T>, String> {
        self.one(name)
            .map(|text| {
                text.parse()
                    .map_err(|_| format!("--{name} is not a number: {text}"))
            })
            .transpose()
    }
}
