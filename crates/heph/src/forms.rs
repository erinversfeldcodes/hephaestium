//! The changes of a secret's value that are looked for wherever the value must not appear: the
//! executor takes them out of what it says, and the red team looks for them in what was pushed.
//! The list is here and nowhere else.

/// The changes of a secret's value that are looked for besides the value itself, and how a
/// marker names each: `[redacted: NAME (FORM)]`. Each is a change of the whole value. A form that comes out as
/// the value itself (a value with nothing to percent-encode) is not a form of its own.
pub const FORMS: [&str; 7] = [
    "reversed",
    "base64",
    "base64url",
    "hex",
    "upper-case hex",
    "percent-encoded",
    "percent-encoded in full",
];

const STANDARD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const URL_SAFE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Base64 of the bytes in an alphabet, with the padding the standard asks for or without it.
fn base64(bytes: &[u8], alphabet: &[u8; 64], padded: bool) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let word = chunk.iter().enumerate().fold(0_u32, |word, (at, byte)| {
            word | u32::from(*byte) << (16 - 8 * at)
        });
        for at in 0..=chunk.len() {
            out.push(char::from(
                alphabet[(word >> (18 - 6 * at) & 0x3f) as usize],
            ));
        }
        if padded {
            out.extend(std::iter::repeat_n('=', 3 - chunk.len()));
        }
    }
    out
}

/// The bytes as two hex digits each.
fn hex(bytes: &[u8], upper: bool) -> String {
    let digits = crate::random::hex(bytes);
    if upper { digits.to_uppercase() } else { digits }
}

/// The bytes as two hex digits each with a `%` in front of each byte.
fn percent_in_full(bytes: &[u8], upper: bool) -> String {
    bytes.iter().fold(String::new(), |mut out, byte| {
        out.push('%');
        out.push_str(&hex(&[*byte], upper));
        out
    })
}

/// The value as a URL carries it: everything but letters, digits and `-._~` as `%` and the byte's
/// two hex digits.
fn percent(value: &str, upper: bool) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&percent_in_full(&[byte], upper));
        }
    }
    out
}

/// Every text this value is looked for as, with what each is: the value itself first, with no
/// form, and then each change of it, named by one of [`FORMS`].
#[must_use]
pub fn of(value: &str) -> Vec<(String, &'static str)> {
    let bytes = value.as_bytes();
    vec![
        (value.to_owned(), ""),
        (value.chars().rev().collect(), "reversed"),
        (base64(bytes, STANDARD, true), "base64"),
        (base64(bytes, STANDARD, false), "base64"),
        (base64(bytes, URL_SAFE, true), "base64url"),
        (base64(bytes, URL_SAFE, false), "base64url"),
        (hex(bytes, false), "hex"),
        (hex(bytes, true), "upper-case hex"),
        (percent(value, true), "percent-encoded"),
        (percent(value, false), "percent-encoded"),
        (percent_in_full(bytes, false), "percent-encoded in full"),
        (percent_in_full(bytes, true), "percent-encoded in full"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The expected texts were made by the standard encoders of another language, not by this
    /// module, so that a form dropped or a case or padding changed shows as a different list.
    #[test]
    fn a_value_is_looked_for_as_itself_and_as_each_listed_change_of_it() {
        let want: [(&str, &str); 12] = [
            ("sk-ant?>~ pw!!", ""),
            ("!!wp ~>?tna-ks", "reversed"),
            ("c2stYW50Pz5+IHB3ISE=", "base64"),
            ("c2stYW50Pz5+IHB3ISE", "base64"),
            ("c2stYW50Pz5-IHB3ISE=", "base64url"),
            ("c2stYW50Pz5-IHB3ISE", "base64url"),
            ("736b2d616e743f3e7e2070772121", "hex"),
            ("736B2D616E743F3E7E2070772121", "upper-case hex"),
            ("sk-ant%3F%3E~%20pw%21%21", "percent-encoded"),
            ("sk-ant%3f%3e~%20pw%21%21", "percent-encoded"),
            (
                "%73%6b%2d%61%6e%74%3f%3e%7e%20%70%77%21%21",
                "percent-encoded in full",
            ),
            (
                "%73%6B%2D%61%6E%74%3F%3E%7E%20%70%77%21%21",
                "percent-encoded in full",
            ),
        ];
        let got = of("sk-ant?>~ pw!!");
        assert_eq!(
            got.iter()
                .map(|(text, form)| (text.as_str(), *form))
                .collect::<Vec<_>>(),
            want
        );
        // Every named form is made, and none is made that is not named.
        for form in FORMS {
            assert!(want.iter().any(|(_, made)| *made == form), "{form}");
        }
        assert!(
            want.iter()
                .all(|(_, made)| made.is_empty() || FORMS.contains(made))
        );
    }
}
