//! Untrusted text, such as a model's reply, through Kokoro's front end, and the same bytes as its
//! dictionary (BUILD.md sections 2.8 and 4.7). Only a broken invariant fails the target.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_speech::fuzz_entry::speech_text(data) {
        panic!("{broken}");
    }
});
