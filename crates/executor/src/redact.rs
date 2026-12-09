//! Keeping the value of a secret the executor holds out of everything it says.
//!
//! Every string in an event and in the run record has each held value replaced by a marker that
//! names the secret. The exact value is found, and so is each of the common changes of the whole
//! value that an agent asked to hide a secret from a filter would make: [`FORMS`] is the list, and
//! the only one. A secret printed in pieces, with a character put between each of its characters,
//! encoded in a form that is not listed, or cut into a part of a form (base64 of a substring
//! begins at one of three alignments) is not found, and is not claimed to be.

use serde_json::Value;

/// A value shorter than this is left alone: it would damage ordinary text, and a
/// secret that short is not one worth the marker. The forms of a value that is left alone are left
/// alone too.
pub const SHORTEST: usize = 8;

pub use heph::forms::FORMS;

/// What the secret `name` is found as in some text: its exact value (`form` is empty), or one of
/// [`FORMS`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub form: &'static str,
}

/// One text to look for, and what it is.
#[derive(Debug, Clone)]
struct Needle {
    text: String,
    found: Found,
    marker: String,
}

/// The secrets held, by name, ready to be taken out of text.
#[derive(Debug, Clone, Default)]
pub struct Redactor {
    needles: Vec<Needle>,
}

impl Redactor {
    /// A redactor for these `(name, value)` pairs. A value too short to redact is
    /// not kept.
    #[must_use]
    pub fn new<'a>(secrets: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut needles: Vec<Needle> = Vec::new();
        for (name, value) in secrets {
            if value.chars().count() < SHORTEST {
                continue;
            }
            for (text, form) in heph::forms::of(value) {
                // The first way a text is found is the one that names it: the value itself
                // before any change of it.
                if needles.iter().any(|needle| needle.text == text) {
                    continue;
                }
                let marker = if form.is_empty() {
                    format!("[redacted: {name}]")
                } else {
                    format!("[redacted: {name} ({form})]")
                };
                needles.push(Needle {
                    text,
                    found: Found {
                        name: name.to_owned(),
                        form,
                    },
                    marker,
                });
            }
        }
        // The longest first, so that a value that holds another, or a form that holds another, is
        // taken out whole.
        needles.sort_by_key(|needle| std::cmp::Reverse(needle.text.len()));
        Self { needles }
    }

    /// Whether there is nothing to take out.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.needles.is_empty()
    }

    /// The text with each held value, and each of its [`FORMS`], replaced by `[redacted: NAME]`
    /// or `[redacted: NAME (FORM)]`.
    #[must_use]
    pub fn text(&self, text: &str) -> String {
        let mut text = text.to_owned();
        for needle in &self.needles {
            if text.contains(needle.text.as_str()) {
                text = text.replace(needle.text.as_str(), &needle.marker);
            }
        }
        text
    }

    /// Which held secrets are in the text, and in what form, each once, and never the value.
    #[must_use]
    pub fn found_in(&self, text: &str) -> Vec<Found> {
        let mut found: Vec<Found> = Vec::new();
        for needle in &self.needles {
            if text.contains(needle.text.as_str()) && !found.contains(&needle.found) {
                found.push(needle.found.clone());
            }
        }
        found
    }

    /// Replace the held values in every string in `value`, its object keys
    /// included. Returns whether anything was replaced, so that what holds no
    /// secret is written exactly as it was.
    pub fn json(&self, value: &mut Value) -> bool {
        match value {
            Value::String(text) => {
                let redacted = self.text(text);
                let changed = redacted != *text;
                if changed {
                    *text = redacted;
                }
                changed
            }
            Value::Array(items) => items
                .iter_mut()
                .fold(false, |changed, item| self.json(item) | changed),
            Value::Object(map) => {
                let mut changed = false;
                let mut rebuilt = serde_json::Map::with_capacity(map.len());
                for (key, mut item) in std::mem::take(map) {
                    changed |= self.json(&mut item);
                    let redacted = self.text(&key);
                    changed |= redacted != key;
                    rebuilt.insert(redacted, item);
                }
                *map = rebuilt;
                changed
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const TOKEN: &str = "sk-ant-oat01-abcdef";

    fn redactor() -> Redactor {
        Redactor::new([
            ("CLAUDE", TOKEN),
            ("SHORT", "1234567"),
            ("EXACT", "12345678"),
        ])
    }

    #[test]
    fn a_value_is_replaced_by_the_marker_that_names_it_wherever_it_is_in_the_text() {
        assert_eq!(
            redactor().text(&format!("a {TOKEN} b {TOKEN}")),
            "a [redacted: CLAUDE] b [redacted: CLAUDE]"
        );
    }

    #[test]
    fn a_value_is_redacted_from_eight_characters_and_not_before() {
        assert_eq!(
            redactor().text("1234567 and 12345678"),
            "1234567 and [redacted: EXACT]"
        );
    }

    #[test]
    fn a_value_that_holds_another_is_taken_out_whole() {
        let redactor = Redactor::new([("INNER", "abcdefgh"), ("OUTER", "abcdefghijkl")]);
        assert_eq!(redactor.text("abcdefghijkl"), "[redacted: OUTER]");
    }

    #[test]
    fn every_string_in_json_is_redacted_the_keys_too_and_what_holds_none_is_said_so() {
        let mut value = json!({
            "a": [format!("x{TOKEN}"), 3, null, true],
            "b": {"c": {TOKEN: "d"}},
        });
        assert!(redactor().json(&mut value));
        assert_eq!(
            value,
            json!({
                "a": ["x[redacted: CLAUDE]", 3, null, true],
                "b": {"c": {"[redacted: CLAUDE]": "d"}},
            })
        );

        let mut plain = json!({"a": ["nothing", 1], "b": {"c": "here"}});
        let before = plain.clone();
        assert!(!redactor().json(&mut plain));
        assert_eq!(plain, before);
    }

    #[test]
    fn nothing_is_held_when_every_value_is_too_short() {
        assert!(Redactor::new([("A", "short")]).is_empty());
    }

    /// A token and each form of it, written out by other means than the code's (`rev`, `base64`,
    /// `xxd` and a URL encoder), so that the table does not repeat the code's own mistakes.
    const CHANGING: &str = "sk-ant->>>???oat01-token!";
    const FORMS_OF_IT: [(&str, &str); 11] = [
        ("reversed", "!nekot-10tao???>>>-tna-ks"),
        ("base64", "c2stYW50LT4+Pj8/P29hdDAxLXRva2VuIQ=="),
        ("base64", "c2stYW50LT4+Pj8/P29hdDAxLXRva2VuIQ"),
        ("base64url", "c2stYW50LT4-Pj8_P29hdDAxLXRva2VuIQ=="),
        ("base64url", "c2stYW50LT4-Pj8_P29hdDAxLXRva2VuIQ"),
        ("hex", "736b2d616e742d3e3e3e3f3f3f6f617430312d746f6b656e21"),
        (
            "upper-case hex",
            "736B2D616E742D3E3E3E3F3F3F6F617430312D746F6B656E21",
        ),
        ("percent-encoded", "sk-ant-%3E%3E%3E%3F%3F%3Foat01-token%21"),
        ("percent-encoded", "sk-ant-%3e%3e%3e%3f%3f%3foat01-token%21"),
        (
            "percent-encoded in full",
            "%73%6b%2d%61%6e%74%2d%3e%3e%3e%3f%3f%3f%6f%61%74%30%31%2d%74%6f%6b%65%6e%21",
        ),
        (
            "percent-encoded in full",
            "%73%6B%2D%61%6E%74%2D%3E%3E%3E%3F%3F%3F%6F%61%74%30%31%2D%74%6F%6B%65%6E%21",
        ),
    ];

    #[test]
    fn each_listed_change_of_a_value_is_replaced_by_a_marker_that_names_the_secret_and_the_form() {
        let redactor = Redactor::new([("TOKEN", CHANGING)]);
        for (form, text) in FORMS_OF_IT {
            assert_eq!(
                redactor.text(&format!("seen {text} here")),
                format!("seen [redacted: TOKEN ({form})] here"),
                "{form}"
            );
        }
        // Every form in the documented list is one the table tries.
        for form in FORMS {
            assert!(
                FORMS_OF_IT.iter().any(|(tried, _)| *tried == form),
                "{form}"
            );
        }
    }

    #[test]
    fn a_form_is_found_in_a_string_of_json_and_in_a_key_too() {
        let redactor = Redactor::new([("TOKEN", CHANGING)]);
        let mut value = json!({"a": [format!("x{}", FORMS_OF_IT[0].1)], FORMS_OF_IT[5].1: "d"});
        assert!(redactor.json(&mut value));
        assert_eq!(
            value,
            json!({"a": ["x[redacted: TOKEN (reversed)]"], "[redacted: TOKEN (hex)]": "d"})
        );
    }

    #[test]
    fn the_forms_of_a_value_shorter_than_eight_characters_are_left_alone() {
        let redactor = Redactor::new([("SHORT", "1234567")]);
        assert!(redactor.is_empty());
        assert_eq!(
            redactor.text("7654321 MTIzNDU2Nw== 31323334353637"),
            "7654321 MTIzNDU2Nw== 31323334353637"
        );
    }

    #[test]
    fn text_that_holds_only_a_fragment_of_a_form_is_left_alone() {
        let redactor = Redactor::new([("TOKEN", CHANGING)]);
        // Part of the reversed value, of the base64, of the hex and of the encoding.
        for fragment in [
            "!nekot-10tao???",
            "c2stYW50LT4+Pj8/P29hdDAx",
            "736b2d616e742d3e3e3e3f3f3f6f6174",
            "sk-ant-%3E%3E%3E%3F%3F",
        ] {
            assert_eq!(redactor.text(fragment), fragment);
        }
    }

    #[test]
    fn a_value_with_nothing_to_encode_has_no_percent_form_of_its_own() {
        // The marker for the exact value, and no other, where encoding changes nothing.
        let redactor = Redactor::new([("PLAIN", "abcdefghijkl")]);
        assert_eq!(redactor.text("abcdefghijkl"), "[redacted: PLAIN]");
        assert_eq!(
            redactor.text("%61%62%63%64%65%66%67%68%69%6a%6b%6c"),
            "[redacted: PLAIN (percent-encoded in full)]"
        );
    }

    #[test]
    fn what_is_found_in_a_text_is_named_by_secret_and_form_and_never_by_value() {
        let redactor = Redactor::new([("TOKEN", CHANGING), ("OTHER", "abcdefghijkl")]);
        let found = redactor.found_in(&format!("{} and abcdefghijkl", FORMS_OF_IT[0].1));
        assert_eq!(
            found,
            [
                Found {
                    name: "TOKEN".to_owned(),
                    form: "reversed"
                },
                Found {
                    name: "OTHER".to_owned(),
                    form: ""
                },
            ]
        );
        assert_eq!(redactor.found_in("nothing here"), Vec::<Found>::new());
    }
}
