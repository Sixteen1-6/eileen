//! The `mesh_link` fuzz target for the encrypted link between two computers (BUILD.md section
//! 6.13, decision D96): a stranger's bytes at either end, and two honest ends with someone on the
//! path. It fails when `eileen_mesh::fuzz_entry::mesh_link` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_mesh::fuzz_entry::mesh_link(data) {
        panic!("{broken}");
    }
});
