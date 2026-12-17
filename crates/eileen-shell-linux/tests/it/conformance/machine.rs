//! The `MachineProbe` suite (`tests/conformance/machine_probe.rs`), the power facts' cases among
//! them, on `FakeMachineProbe` (`fake`) and on `LinuxMachineProbe` over a fixture machine's tree,
//! with fake `UPower` and power-profiles-daemon services on the private bus for its `watch`
//! (`linux`).

mod fake;
mod linux;

use super::verdict;

#[path = "../../conformance/machine_probe.rs"]
#[expect(unreachable_pub, reason = "the suites' items are public in eileen-platform, their home")]
mod suite;
