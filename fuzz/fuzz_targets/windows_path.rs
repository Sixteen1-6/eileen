//! Worker paths through both Windows path checks (WP2, BUILD.md section 2.12).

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_runtime::fuzz_entry::windows_path(data) {
        panic!("{broken}");
    }
});
