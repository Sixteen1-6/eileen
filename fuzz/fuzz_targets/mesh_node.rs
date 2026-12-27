//! The `mesh_node` fuzz target for what two Mesh nodes say over their link (BUILD.md section
//! 6.13): each line is one message from the other node. It fails when
//! `eileen_mesh::fuzz_entry::mesh_node` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_mesh::fuzz_entry::mesh_node(data) {
        panic!("{broken}");
    }
});
