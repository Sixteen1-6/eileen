//! The entry point of the `job_log` fuzz target: the log of a job, to which a test, a tool or an
//! input that is being fuzzed can print anything. `cargo xtask failures` reads it. Its seed corpus
//! under `fuzz/corpus/job_log/` replays as an ordinary test (`it::fuzz_corpus`).

use crate::failures::describe;

/// The most that is said of a log, with room for the end of a text that was cut.
const MOST_BYTES: usize = 20_100;

/// Every word that the command says itself.
const WORDS: &str = "a again and begins does empty ended every failed fit had here in is it last \
    log long more names not of passed printed report round rounds run said same see show step \
    stopped test tests that the them there this tried was what when which with";

/// What the command puts around a code block.
const FENCE: &str = "````";

/// Reads the log of a job. Whatever the log holds, what is said of it can go into an issue: it is
/// short, and all that comes from the log is in code.
pub fn job_log(data: &[u8]) -> Result<(), &'static str> {
    let said = describe(&String::from_utf8_lossy(data));
    if said.len() > MOST_BYTES {
        return Err("too much is said of the log");
    }
    if !is_words_and_code(&said) {
        return Err("what is said of the log is more than code, numbers and the command's words");
    }
    Ok(())
}

/// Whether the Markdown is printable, ends its code blocks and has nothing outside of code but
/// [`WORDS`] and numbers.
fn is_words_and_code(markdown: &str) -> bool {
    let is_known = |word: &str| {
        let word = word.strip_suffix(['.', ',', ':']).unwrap_or(word);
        ["", "-"].contains(&word)
            || WORDS.split(' ').any(|known| word.eq_ignore_ascii_case(known))
            || word.bytes().all(|byte| byte.is_ascii_digit() || byte == b',')
    };
    let mut block = false;
    for line in markdown.lines() {
        let expected = if block {
            block = line != FENCE;
            !block || !line.contains(FENCE)
        } else if line.starts_with(FENCE) {
            block = true;
            line.strip_prefix(FENCE) == Some("text")
        } else {
            // Every other part is between backticks, and none of those is empty.
            let parts: Vec<&str> = line.split('`').collect();
            parts.len() % 2 == 1
                && parts.iter().skip(1).step_by(2).all(|code| !code.trim().is_empty())
                && parts.iter().step_by(2).flat_map(|text| text.split(' ')).all(is_known)
        };
        if !expected || !line.bytes().all(|byte| (b' '..=b'~').contains(&byte)) {
            return false;
        }
    }
    !block
}

#[cfg(test)]
mod tests {
    use super::is_words_and_code;

    #[test]
    fn what_a_log_holds_is_noticed_outside_of_code() {
        for said in ["1 test of 3,071 failed.\n\n- `@a #1`\n", "````text\n@a\n```\n````\n", ""] {
            assert!(is_words_and_code(said), "{said}");
        }
        for said in [
            "@a failed.\n",
            "demo failed.\n",
            "`demo` failed: `a\n",
            "`` failed.\n",
            "`\u{1b}[31m` failed.\n",
            "```text\na\n```\n",
            "````sh\na\n````\n",
            "````text\na\n",
            "````text\n`````\n@a\n````\n",
        ] {
            assert!(!is_words_and_code(said), "{said}");
        }
    }
}
