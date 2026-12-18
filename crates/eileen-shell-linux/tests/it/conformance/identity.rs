//! The `MachineIdentity` suite (`tests/conformance/machine_identity.rs`) on `FakeMachineIdentity`
//! (`fake`) and on `FileMachineIdentity`, which serves the trait on Linux from `eileen-platform`,
//! over a root of each test's own (`linux`), where two Linux properties of it are checked beside
//! the suite's cases.

mod fake;
mod linux;

use super::verdict;

#[path = "../../conformance/machine_identity.rs"]
#[expect(unreachable_pub, reason = "the suites' items are public in eileen-platform, their home")]
mod suite;
