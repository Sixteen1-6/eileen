//! The default microphone and speakers as streams: which device, in which format, and what ends
//! or outdates a stream on it.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use crate::access::{MicrophoneAccess, microphone_access};
use crate::ffi::{self, Heard, Listening, Played, Unit, Way};
use crate::{CoreAudioError, Layout};

/// What happened to a stream's device. The stream is to be closed, and another opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Change {
    /// Another device is the default now, or none is.
    Default,
    /// The device is gone.
    Gone,
    /// The device runs at another rate or with other channels.
    Layout,
}

/// The default device one way, as it was when it was asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Device {
    id: u32,
    way: Way,
    /// The device's own.
    layout: Layout,
}

impl Device {
    fn of(way: Way) -> Result<Self, CoreAudioError> {
        let id = ffi::default_device(way)?.ok_or(CoreAudioError::NoDevice)?;
        Ok(Self { id, way, layout: ffi::layout(id, way)? })
    }

    /// What has happened to it since, if anything has.
    fn change(self) -> Option<Change> {
        let alive = ffi::is_alive(self.id);
        self.changed(ffi::default_device(self.way), alive, ffi::layout(self.id, self.way))
    }

    /// As [`Self::change`], of what was read. A default that cannot be read is no news of this
    /// device, and one whose layout cannot be read has lost it.
    fn changed(
        self,
        default: Result<Option<u32>, CoreAudioError>,
        alive: bool,
        layout: Result<Layout, CoreAudioError>,
    ) -> Option<Change> {
        if !alive {
            Some(Change::Gone)
        } else if default.is_ok_and(|default| default != Some(self.id)) {
            Some(Change::Default)
        } else if layout != Ok(self.layout) {
            Some(Change::Layout)
        } else {
            None
        }
    }

    /// Calls `changed` once something happens to the device, now if it has already: after the
    /// listeners are there, so nothing falls between the first look at it and them.
    fn watch(
        self,
        changed: impl Fn(Change) + Send + Sync + 'static,
    ) -> Result<Listening, CoreAudioError> {
        let look = Arc::new(move || {
            if let Some(change) = self.change() {
                changed(change);
            }
        });
        let again = Arc::clone(&look);
        let listening = Listening::start(self.id, self.way, move || again())?;
        look();
        Ok(listening)
    }
}

/// The default microphone, not open yet.
#[derive(Debug, Clone, Copy)]
pub struct Microphone {
    device: Device,
    /// Frames, at its own rate.
    delay: u32,
}

impl Microphone {
    /// The device that is the default now.
    ///
    /// # Errors
    ///
    /// [`CoreAudioError::NoDevice`] without one, and what Core Audio refused.
    pub fn find() -> Result<Self, CoreAudioError> {
        let device = Device::of(Way::In)?;
        // One that cannot be read is taken for none: the stamps are late, not the audio.
        let delay = ffi::capture_delay(device.id).unwrap_or(0);
        Ok(Self { device, delay })
    }

    /// The format its buffers come in: its own rate, and its first two channels at most.
    #[must_use]
    pub fn layout(&self) -> Layout {
        let Layout { sample_rate_hz, channels } = self.device.layout;
        Layout { sample_rate_hz, channels: channels.min(2) }
    }

    /// How long after a sample is heard it reaches the stream, before the buffer it is in: the
    /// device's latency and safety offset, and its stream's latency. some 127 ms on an iPhone used
    /// as a Mac's microphone, under 2 ms on a Mac's own.
    #[must_use]
    pub fn delay(&self) -> Duration {
        as_time(self.delay, self.device.layout.sample_rate_hz)
    }

    /// Opens it, without starting it. Its real-time thread gives `heard` each buffer, interleaved,
    /// and Core Audio's notification thread calls `changed` when the stream is to be opened again.
    ///
    /// # Errors
    ///
    /// [`CoreAudioError::NoAccess`] unless the user has allowed it, so that opening it never brings
    /// up a dialog or a stream of zeros; and what Core Audio refused.
    pub fn open(
        self,
        heard: impl FnMut(&[f32]) + Send + 'static,
        changed: impl Fn(Change) + Send + Sync + 'static,
    ) -> Result<Stream, CoreAudioError> {
        allowed(microphone_access())?;
        let unit = Unit::<Heard>::capturing(self.device.id, self.layout(), Box::new(heard))?;
        Ok(Stream { unit: Either::Heard(unit), _listening: self.device.watch(changed)? })
    }
}

/// `frames` at `rate_hz`, to the nanosecond below; none at no rate.
fn as_time(frames: u32, rate_hz: u32) -> Duration {
    let nanos = u64::from(frames).saturating_mul(1_000_000_000);
    Duration::from_nanos(nanos.checked_div(rate_hz.into()).unwrap_or(0))
}

/// The gate before every open of the microphone.
const fn allowed(access: MicrophoneAccess) -> Result<(), CoreAudioError> {
    match access {
        MicrophoneAccess::Allowed => Ok(()),
        MicrophoneAccess::Undecided | MicrophoneAccess::Restricted | MicrophoneAccess::Denied => {
            Err(CoreAudioError::NoAccess(access))
        }
    }
}

/// The default speakers, not open yet.
#[derive(Debug, Clone, Copy)]
pub struct Speakers(Device);

impl Speakers {
    /// The device that is the default now.
    ///
    /// # Errors
    ///
    /// [`CoreAudioError::NoDevice`] without one, and what Core Audio refused.
    pub fn find() -> Result<Self, CoreAudioError> {
        Device::of(Way::Out).map(Self)
    }

    /// Opens it, without starting it. Its real-time thread has `fill` fill each buffer,
    /// interleaved in `layout`, which Core Audio converts to the device's own rate and channels;
    /// its notification thread calls `changed` when the stream is to be opened again.
    ///
    /// # Errors
    ///
    /// What Core Audio refused.
    pub fn open(
        self,
        layout: Layout,
        fill: impl FnMut(&mut [f32]) + Send + 'static,
        changed: impl Fn(Change) + Send + Sync + 'static,
    ) -> Result<Stream, CoreAudioError> {
        let unit = Unit::<Played>::playing(self.0.id, layout, Box::new(fill))?;
        Ok(Stream { unit: Either::Played(unit), _listening: self.0.watch(changed)? })
    }
}

/// An open stream. Dropping it closes the device, waits for its callback to end and frees it: the
/// microphone's indicator goes out with it.
pub struct Stream {
    // Before the listeners, so the device closes first.
    unit: Either,
    _listening: Listening,
}

enum Either {
    Heard(Unit<Heard>),
    Played(Unit<Played>),
}

impl fmt::Debug for Stream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Stream").finish_non_exhaustive()
    }
}

impl Stream {
    /// Starts it.
    ///
    /// # Errors
    ///
    /// What Core Audio refused.
    pub fn start(&self) -> Result<(), CoreAudioError> {
        match &self.unit {
            Either::Heard(unit) => unit.start(),
            Either::Played(unit) => unit.start(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{Change, Device, allowed, as_time};
    use crate::ffi::Way;
    use crate::{CoreAudioError, Layout, MicrophoneAccess, Status};

    const OWN: Layout = Layout { sample_rate_hz: 48_000, channels: 2 };
    const REFUSED: CoreAudioError = CoreAudioError::Refused { step: "answer", status: Status(1) };

    #[test]
    fn the_microphone_opens_only_when_the_user_allowed_it() {
        assert_eq!(allowed(MicrophoneAccess::Allowed), Ok(()));
        for access in
            [MicrophoneAccess::Undecided, MicrophoneAccess::Restricted, MicrophoneAccess::Denied]
        {
            assert_eq!(allowed(access), Err(CoreAudioError::NoAccess(access)));
        }
    }

    #[test]
    fn a_stream_is_outdated_by_a_new_default_a_lost_device_and_another_layout() {
        let device = Device { id: 7, way: Way::In, layout: OWN };
        let headset = Layout { sample_rate_hz: 24_000, channels: 1 };
        for (default, alive, layout, change) in [
            (Ok(Some(7)), true, Ok(OWN), None),
            (Ok(Some(8)), true, Ok(OWN), Some(Change::Default)),
            (Ok(None), true, Ok(OWN), Some(Change::Default)),
            (Err(REFUSED), true, Ok(OWN), None),
            (Ok(Some(8)), false, Err(REFUSED), Some(Change::Gone)),
            (Ok(Some(7)), true, Ok(headset), Some(Change::Layout)),
            (Ok(Some(7)), true, Err(REFUSED), Some(Change::Layout)),
        ] {
            assert_eq!(device.changed(default, alive, layout), change);
        }
    }

    #[test]
    fn a_delay_in_frames_is_read_as_time_at_the_devices_rate() {
        // An iPhone's latency and safety offset, as one Mac read them.
        assert_eq!(as_time(6_100, 48_000), Duration::from_nanos(127_083_333));
        assert_eq!(as_time(24, 24_000), Duration::from_millis(1));
        assert_eq!(
            (as_time(u32::MAX, 1), as_time(480, 0)),
            (Duration::from_secs(4_294_967_295), Duration::ZERO)
        );
    }

    #[test]
    fn a_device_that_stays_as_it_is_brings_no_change() {
        // A CI machine may have no audio device.
        let Ok(device) = Device::of(Way::Out) else { return };
        assert_eq!(device.change(), None);
        let nowhere = Device { id: u32::MAX, ..device };
        assert_eq!(nowhere.change(), Some(Change::Gone));
    }
}
