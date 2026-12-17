//! The `mesh_daemon_line` fuzz target for the Mesh daemon's local socket frames (BUILD.md
//! section 6.13). It fails when `eileen_mesh::fuzz_entry::mesh_daemon_line` reports a broken
//! invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_mesh::fuzz_entry::mesh_daemon_line(data) {
        panic!("{broken}");
    }
});
