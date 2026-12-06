//! Small things about text that more than one part of `heph` needs: the front of a string that
//! may be shorter than asked, and the one rule for what a name may be made of.

/// At most the first `most` characters of `text`: the whole of it when it is shorter, and never a
/// cut inside a character. A short commit hash is written with this, since a hash from a
/// stand-in or an abbreviated one need not be as long as a full one.
#[must_use]
pub fn short(text: &str, most: usize) -> &str {
    match text.char_indices().nth(most) {
        Some((end, _)) => &text[..end],
        None => text,
    }
}

/// Whether text is a name: one or more of letters, digits, `-` and `_`. A name is safe to use as
/// a file name or a path segment, since it holds no separator and cannot be `.` or `..`.
#[must_use]
pub fn is_name(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Whether a path written in a corpus or an argument stays inside the directory it is joined to:
/// relative, with no `..`, and no root or prefix.
#[must_use]
pub fn stays_inside(path: &str) -> bool {
    use std::path::Component;
    !path.is_empty()
        && std::path::Path::new(path)
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_front_of_a_short_string_is_all_of_it() {
        assert_eq!(short("abc", 10), "abc");
        assert_eq!(short("", 10), "");
        assert_eq!(short("abcdefghijkl", 10), "abcdefghij");
        assert_eq!(short("abcdefghij", 10), "abcdefghij");
    }

    #[test]
    fn the_front_of_a_string_is_never_cut_inside_a_character() {
        assert_eq!(short("\u{e9}\u{e9}\u{e9}", 2), "\u{e9}\u{e9}");
        assert_eq!(short("\u{1F600}\u{1F600}", 1), "\u{1F600}");
    }

    #[test]
    fn a_name_is_letters_digits_hyphens_and_underscores() {
        for ok in ["a", "A-1_b", "0"] {
            assert!(is_name(ok), "{ok}");
        }
        for bad in ["", ".", "..", "a/b", "a b", "a.b", "\u{e9}", "../x"] {
            assert!(!is_name(bad), "{bad}");
        }
    }

    #[test]
    fn a_path_stays_inside_only_when_it_is_relative_and_never_goes_up() {
        for ok in ["a", "a/b.txt", "./a", "a/./b"] {
            assert!(stays_inside(ok), "{ok}");
        }
        for bad in ["", "..", "../x", "a/../../x", "/etc/passwd", "a/.."] {
            assert!(!stays_inside(bad), "{bad}");
        }
    }
}
