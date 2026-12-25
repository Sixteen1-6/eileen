//! Another computer's words, made safe to show.

use eileen_contracts::desktop::sanitize;

/// `text` on one line, without the characters that a terminal obeys, or that hide or turn around
/// what a person reads. Whatever another computer wrote goes through here before it reaches a
/// terminal or a log: a refusal's code and text, a release, a label, a folder.
#[must_use]
pub fn one_line(text: &str) -> String {
    sanitize(text, usize::MAX).get().replace(['\n', '\t'], " ")
}

#[cfg(test)]
mod tests {
    use super::one_line;

    #[test]
    fn another_computers_words_move_no_cursor_and_start_no_line() {
        let shown =
            one_line("0.2\r\n\u{1b}[2J\u{1b}]0;owned\u{7}\tof\u{202e}noitar\u{2066} \u{9b}1m");
        assert_eq!(shown, "0.2 [2J]0;owned ofnoitar 1m");
        assert_eq!(one_line("Grüße, 東京 🎬 C:\\work"), "Grüße, 東京 🎬 C:\\work", "words stay");
    }
}
