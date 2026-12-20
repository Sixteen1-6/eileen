//! The `PathProbe` suite (`tests/conformance/path_probe.rs`) on `FakePathProbe` (`fake`), with
//! Windows' paths, and on `LinuxPathProbe` over real files in a folder of each test's own and a
//! recorded copy of this machine's `mountinfo`, whose line for the files' mount the stage rewrites
//! (`linux`).

mod fake;
mod linux;

use super::verdict;

#[path = "../../conformance/path_probe.rs"]
#[expect(unreachable_pub, reason = "the suites' items are public in eileen-platform, their home")]
mod suite;
