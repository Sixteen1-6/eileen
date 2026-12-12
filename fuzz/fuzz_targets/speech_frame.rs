//! Raw speech pipe bytes for all three readers (BUILD.md sections 3.3.7 and 4.7).
//! Only a broken reader or round-trip invariant fails the target.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_speech::fuzz_entry::speech_frame(data) {
        panic!("{broken}");
    }
});
