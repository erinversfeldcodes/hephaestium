//! The small things done to text that goes into a prompt or a file, in one place: a fence a text
//! cannot end, and cuts that never split a character.

/// The longest run of backticks in `text`.
#[must_use]
pub fn longest_backtick_run(text: &str) -> usize {
    let mut longest = 0;
    let mut run = 0;
    for c in text.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    longest
}

/// A fence longer than any run of backticks in `text`, so the text cannot end it early.
#[must_use]
pub fn fence_for(text: &str) -> String {
    "`".repeat((longest_backtick_run(text) + 1).max(3))
}

/// The last `max` bytes of `text` or a little less, starting on a character boundary.
#[must_use]
pub fn end_of(text: &str, max: usize) -> &str {
    let mut start = text.len().saturating_sub(max);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

/// The first `max` bytes of `text` or a little less, ending on a character boundary.
#[must_use]
pub fn start_of(text: &str, max: usize) -> &str {
    let mut end = max.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fence_is_longer_than_any_run_in_the_text_and_never_shorter_than_three() {
        assert_eq!(fence_for("plain"), "```");
        assert_eq!(fence_for("a ``` b"), "````");
        assert_eq!(fence_for("`````"), "``````");
        assert_eq!(fence_for("`` ```` `"), "`````");
    }

    #[test]
    fn a_cut_never_splits_a_character() {
        let text = "aé";
        assert_eq!(start_of(text, 2), "a");
        assert_eq!(start_of(text, 3), "aé");
        assert_eq!(end_of(text, 1), "");
        assert_eq!(end_of(text, 2), "é");
        assert_eq!(start_of("abc", 10), "abc");
        assert_eq!(end_of("abc", 10), "abc");
    }
}
