//! The `mesh_agents` fuzz target for what two computers say about agents over their link (BUILD.md
//! section 6.13), both ways: the requests that a computer's book of agents settles, and the lists,
//! pages, entries and refusals that its home hears. It fails when
//! `eileen_mesh::fuzz_entry::mesh_agents` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_mesh::fuzz_entry::mesh_agents(data) {
        panic!("{broken}");
    }
});
