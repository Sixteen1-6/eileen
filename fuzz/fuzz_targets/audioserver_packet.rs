//! The `audioserver_packet` fuzz target of BUILD.md section 4.7.
//! Its input: packets from the audio server's socket into the PulseAudio protocol client's packet
//! and tagstruct parser.
//! It fails when `eileen_audioserver_linux::fuzz_entry::audioserver_packet` reports a broken
//! invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_audioserver_linux::fuzz_entry::audioserver_packet(data) {
        panic!("{broken}");
    }
});
