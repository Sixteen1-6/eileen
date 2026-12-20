//! The `mesh_websocket` fuzz target for the WebSocket under the Mesh daemon's local socket
//! (BUILD.md section 6.13): the answer to the upgrade and the frames after it. It fails when
//! `eileen_mesh::fuzz_entry::mesh_websocket` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_mesh::fuzz_entry::mesh_websocket(data) {
        panic!("{broken}");
    }
});
