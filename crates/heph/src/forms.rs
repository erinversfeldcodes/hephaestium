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

/// The bytes as two hex digits each, with `before` in front of each byte.
fn hex(bytes: &[u8], before: &str, upper: bool) -> String {
    bytes.iter().fold(String::new(), |mut out, byte| {
        out.push_str(before);
        let digits = if upper {
            format!("{byte:02X}")
        } else {
            format!("{byte:02x}")
        };
        out.push_str(&digits);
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
            out.push_str(&hex(&[byte], "%", upper));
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
        (hex(bytes, "", false), "hex"),
        (hex(bytes, "", true), "upper-case hex"),
        (percent(value, true), "percent-encoded"),
        (percent(value, false), "percent-encoded"),
        (hex(bytes, "%", false), "percent-encoded in full"),
        (hex(bytes, "%", true), "percent-encoded in full"),
    ]
}
