//! [`MachineChanges`]: what `MachineProbe::watch` reports on Linux, and from where. BUILD.md
//! section 2.16 reads the facts again when the power source, battery saver or the display count
//! changes; `eileen-platform`'s `MachineChange` names those three.
//!
//! - `PowerSource` and `BatterySaver` come from [`PowerChanges`], the stream of new power states
//!   that `UPower`'s and the profiles daemon's signals on the system bus drive (the `upower`
//!   module). A new state whose `has_battery` or `on_battery` differs from the one before is
//!   `PowerSource`, one whose `battery_saver` differs is `BatterySaver`, and one that changes both
//!   is both, the power source first.
//! - `Displays` comes from the display half, the kernel's `drm` uevents on its netlink socket
//!   and a count of the connected DRM connectors after each burst of them, when the count
//!   differs (the `displays` module). A watch whose socket did not open has no display half.
//! - Memory pressure is no `MachineChange`: the 5 s memory sample serves it
//!   ([`LinuxSystemMemory`](crate::LinuxSystemMemory)), and a trigger on `/proc/pressure/memory`
//!   would add nothing the core reads.
//!
//! # Traps
//!
//! - It follows [`PowerChanges`]' rules and traps: poll it steadily or drop it, inside the tokio
//!   runtime; its first reading may have the bus start a daemon, its later ones never do.
//! - Its power changes end when the system bus's connection closes, and nothing reports one
//!   after that; the display changes go on, so the stream ends only when both have.

use std::pin::Pin;
use std::task::{Context, Poll, ready};

use eileen_contracts::machine::PowerState;
use eileen_dbus_linux::Stream;
use eileen_platform::MachineChange;

use crate::PowerChanges;
use crate::displays::DisplayChanges;

/// The machine's changes as `MachineProbe::watch` reports them, from the power states that
/// [`PowerChanges`] yields and the display count's changes: a stream the caller drives, which
/// spawns nothing in its runtime. It ends when the power stream does, and the display half if
/// it has one.
#[derive(Debug)]
pub struct MachineChanges {
    /// The power states.
    power: PowerChanges,
    /// The state the last change came from, or the one the power stream started from.
    last: PowerState,
    /// A `BatterySaver` that came with a `PowerSource`, yielded next.
    saver_next: bool,
    /// The display count's changes, until they end.
    displays: Option<DisplayChanges>,
}

impl MachineChanges {
    /// The changes of `power`'s states, from the state it last yielded.
    #[must_use]
    pub const fn new(power: PowerChanges) -> Self {
        Self { last: power.state(), power, saver_next: false, displays: None }
    }

    /// The changes, and the display count's from `displays`.
    pub(crate) fn with_displays(mut self, displays: Option<DisplayChanges>) -> Self {
        self.displays = displays;
        self
    }

    /// The next change; `None` once the power stream, and the display half if any, have ended.
    pub async fn next(&mut self) -> Option<MachineChange> {
        std::future::poll_fn(|cx| Pin::new(&mut *self).poll_next(cx)).await
    }

    /// The next change of the power states; `None` once they have ended.
    fn poll_power(&mut self, cx: &mut Context<'_>) -> Poll<Option<MachineChange>> {
        loop {
            if std::mem::take(&mut self.saver_next) {
                return Poll::Ready(Some(MachineChange::BatterySaver));
            }
            let Some(state) = ready!(Pin::new(&mut self.power).poll_next(cx)) else {
                return Poll::Ready(None);
            };
            let before = std::mem::replace(&mut self.last, state);
            let (power, saver) = changed(before, state);
            if power {
                self.saver_next = saver;
                return Poll::Ready(Some(MachineChange::PowerSource));
            }
            if saver {
                return Poll::Ready(Some(MachineChange::BatterySaver));
            }
        }
    }
}

impl Stream for MachineChanges {
    type Item = MachineChange;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<MachineChange>> {
        let this = &mut *self;
        let power = this.poll_power(cx);
        if let Poll::Ready(Some(change)) = power {
            return Poll::Ready(Some(change));
        }
        if let Some(displays) = this.displays.as_mut() {
            match Pin::new(displays).poll_next(cx) {
                Poll::Ready(Some(_count)) => return Poll::Ready(Some(MachineChange::Displays)),
                Poll::Ready(None) => this.displays = None,
                Poll::Pending => {}
            }
        }
        if power.is_ready() && this.displays.is_none() { Poll::Ready(None) } else { Poll::Pending }
    }
}

/// Whether the power source and whether battery saver changed from `before` to `after`.
const fn changed(before: PowerState, after: PowerState) -> (bool, bool) {
    let power = before.has_battery != after.has_battery || before.on_battery != after.on_battery;
    (power, before.battery_saver != after.battery_saver)
}

#[cfg(test)]
mod tests {
    use eileen_contracts::machine::PowerState;

    use super::changed;

    const fn state(has_battery: bool, on_battery: bool, battery_saver: bool) -> PowerState {
        PowerState { has_battery, on_battery, battery_saver }
    }

    #[test]
    fn the_battery_and_the_source_are_the_power_source_and_the_profile_battery_saver() {
        let mains = state(true, false, false);
        assert_eq!(changed(mains, state(true, true, false)), (true, false), "unplugged");
        assert_eq!(changed(mains, state(false, false, false)), (true, false), "battery removed");
        assert_eq!(changed(mains, state(true, false, true)), (false, true), "saver on");
        assert_eq!(changed(mains, state(true, true, true)), (true, true), "both at once");
        assert_eq!(changed(mains, mains), (false, false), "nothing");
        let ups = state(false, true, false);
        assert_eq!(changed(state(false, false, false), ups), (true, false), "a UPS discharging");
    }
}
