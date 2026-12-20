//! The `SystemMemory` suite (`tests/conformance/system_memory.rs`) on `FakeSystemMemory` (`fake`)
//! and on `LinuxSystemMemory` over a fixture machine's tree, at a manual clock's time (`linux`).

mod fake;
mod linux;

use super::verdict;

#[path = "../../conformance/system_memory.rs"]
#[expect(unreachable_pub, reason = "the suites' items are public in eileen-platform, their home")]
mod suite;
