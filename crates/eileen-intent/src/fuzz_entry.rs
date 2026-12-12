//! The `command_grammar` fuzz target (BUILD.md section 4.7). The corpus replays through this
//! entry in `it::fuzz_corpus` on every platform.

use crate::Grammar;

/// Case and hesitation preserve a fixed command. Negation and a second request invalidate it.
pub fn command_grammar(data: &[u8]) -> Result<(), &'static str> {
    let text = String::from_utf8_lossy(data);
    let command = Grammar::fixed(&text);
    if Grammar::fixed(&text.to_ascii_uppercase()) != command {
        return Err("case changed a fixed command");
    }
    if Grammar::fixed(&format!("um, {text}")) != command {
        return Err("a filler changed a fixed command");
    }
    if Grammar::fixed(&format!("never {text}")).is_some() {
        return Err("a fixed command ignored a negation");
    }
    if Grammar::fixed(&format!("{text} and wait")).is_some() {
        return Err("a fixed command ignored another request");
    }
    Ok(())
}
