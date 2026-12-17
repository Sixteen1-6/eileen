//! Exercise the incident reader without touching the file system.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_runtime::fuzz_entry::incident_bundle(data) {
        panic!("{broken}");
    }
});
