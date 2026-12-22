//! The head of a server's answer to `eileen-speech setup` (BUILD.md sections 4.2 and 4.7).
//! Only a broken invariant fails the target.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_speech::fuzz_entry::download_head(data) {
        panic!("{broken}");
    }
});
