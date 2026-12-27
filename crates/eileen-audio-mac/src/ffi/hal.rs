//! The audio devices' properties: which device is the default, whether it is there, its rate,
//! channels and capture delay, and a call when any of them changes.

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError};
use std::{ptr, slice};

use super::unit::Buffer;
use super::{check, code, size_of_c};
use crate::{CoreAudioError, Layout};

/// `AudioObjectPropertyAddress`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(super) struct Address {
    selector: u32,
    scope: u32,
    element: u32,
}

type Listener = unsafe extern "C" fn(u32, u32, *const Address, *mut c_void) -> i32;

// CoreAudio/AudioHardware.h.
#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyData(
        object: u32,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
        data: *mut c_void,
    ) -> i32;
    fn AudioObjectSetPropertyData(
        object: u32,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: u32,
        data: *const c_void,
    ) -> i32;
    fn AudioObjectAddPropertyListener(
        object: u32,
        address: *const Address,
        listener: Listener,
        client: *mut c_void,
    ) -> i32;
    fn AudioObjectRemovePropertyListener(
        object: u32,
        address: *const Address,
        listener: Listener,
        client: *mut c_void,
    ) -> i32;
}

/// `kAudioObjectSystemObject`.
pub(super) const SYSTEM: u32 = 1;

const GLOBAL: u32 = code(*b"glob");

pub(super) const fn global(selector: [u8; 4]) -> Address {
    Address { selector: code(selector), scope: GLOBAL, element: 0 }
}

const IS_ALIVE: Address = global(*b"livn");
const NOMINAL_RATE: Address = global(*b"nsrt");
const RUN_LOOP: Address = global(*b"rnlp");

/// Which way a device's audio goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Way {
    /// Captured.
    In,
    /// Played.
    Out,
}

impl Way {
    const fn default_device(self) -> Address {
        match self {
            Self::In => global(*b"dIn "),
            Self::Out => global(*b"dOut"),
        }
    }

    const fn scope(self) -> u32 {
        match self {
            Self::In => code(*b"inpt"),
            Self::Out => code(*b"outp"),
        }
    }

    /// The channels of each of a device's streams.
    const fn streams(self) -> Address {
        Address { selector: code(*b"slay"), scope: self.scope(), element: 0 }
    }
}

/// A property of one way of a device, or of a process.
pub(super) const fn one_way(way: Way, selector: [u8; 4]) -> Address {
    Address { selector: code(selector), scope: way.scope(), element: 0 }
}

const fn input(selector: [u8; 4]) -> Address {
    one_way(Way::In, selector)
}

/// A C value a property is read into: whatever Core Audio writes there is one, and so is what is
/// there before.
pub(super) trait Plain: Default {}
impl Plain for u32 {}
impl Plain for f64 {}
impl Plain for Streams {}
impl Plain for [u32; MAX_STREAMS] {}

/// The most streams of one device that are read; one with more is refused. A device has one or
/// two, and one put together from others the sum of theirs.
const MAX_STREAMS: usize = 16;

/// An `AudioBufferList` with room for [`MAX_STREAMS`].
#[repr(C)]
#[derive(Default)]
struct Streams {
    count: u32,
    buffers: [Buffer; MAX_STREAMS],
}

pub(super) fn read<T: Plain>(
    object: u32,
    address: Address,
    step: &'static str,
) -> Result<T, CoreAudioError> {
    let mut value = T::default();
    let _written = read_list(object, address, slice::from_mut(&mut value), step)?;
    Ok(value)
}

/// Reads a property that is a list into the front of `into`, and says how many of it were written.
pub(super) fn read_list<T: Plain>(
    object: u32,
    address: Address,
    into: &mut [T],
    step: &'static str,
) -> Result<usize, CoreAudioError> {
    let mut size = u32::try_from(size_of_val(into)).unwrap_or(0);
    let (to, room) = (into.as_mut_ptr().cast(), &raw mut size);
    // SAFETY: `to` is `size` bytes of `Plain` values, so whatever is written there is one, the
    // pointers live through the call, and no property read here takes a qualifier.
    let status =
        unsafe { AudioObjectGetPropertyData(object, &raw const address, 0, ptr::null(), room, to) };
    check(status, step)?;
    Ok(usize::try_from(size).unwrap_or(0) / size_of::<T>())
}

/// The default device's id; `None` when there is no such device.
pub(crate) fn default_device(way: Way) -> Result<Option<u32>, CoreAudioError> {
    let id = read::<u32>(SYSTEM, way.default_device(), "name the default device")?;
    Ok((id != 0).then_some(id))
}

/// Whether the device is still there. One that is not can refuse the question too.
pub(crate) fn is_alive(device: u32) -> bool {
    read::<u32>(device, IS_ALIVE, "say whether it is there").is_ok_and(|alive| alive != 0)
}

/// The rate a device runs at and how many channels it has one way.
pub(crate) fn layout(device: u32, way: Way) -> Result<Layout, CoreAudioError> {
    let rate = read::<f64>(device, NOMINAL_RATE, "give the device's rate")?;
    let streams = read::<Streams>(device, way.streams(), "give the device's channels")?;
    let count = usize::try_from(streams.count).unwrap_or(usize::MAX);
    let channels = streams.buffers.iter().take(count).map(|stream| stream.channels).sum();
    Ok(Layout { sample_rate_hz: whole(rate), channels })
}

/// The frames by which a device's captured audio reaches the unit after it was heard: the device's
/// latency, its safety offset and its first input stream's latency, which Core Audio counts before a
/// buffer reaches the unit. A device that has no such stream adds none for it.
pub(crate) fn capture_delay(device: u32) -> Result<u32, CoreAudioError> {
    let latency = read::<u32>(device, input(*b"ltnc"), "give the device's latency")?;
    let offset = read::<u32>(device, input(*b"saft"), "give the device's safety offset")?;
    let [first, ..] = read::<[u32; MAX_STREAMS]>(device, input(*b"stm#"), "give its streams")?;
    let stream = match first {
        0 => 0,
        first => read::<u32>(first, global(*b"ltnc"), "give the stream's latency")?,
    };
    Ok(latency.saturating_add(offset).saturating_add(stream))
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a rate in hertz; the cast clamps, and takes a NaN to zero, which no caller takes"
)]
const fn whole(rate: f64) -> u32 {
    rate.round() as u32
}

/// What a listener calls when a property changed.
type Notify = Arc<dyn Fn() + Send + Sync>;

/// The calls listeners make, by the key Core Audio holds for each. A key, not a pointer: a
/// notification can still be on its way when its listener is removed, and then finds nothing here
/// instead of freed memory.
static NOTIFIES: Mutex<BTreeMap<usize, Notify>> = Mutex::new(BTreeMap::new());
static NEXT_KEY: AtomicUsize = AtomicUsize::new(1);

fn notifies() -> MutexGuard<'static, BTreeMap<usize, Notify>> {
    NOTIFIES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs on Core Audio's notification thread, never on an audio thread.
unsafe extern "C" fn notified(_: u32, _: u32, _: *const Address, client: *mut c_void) -> i32 {
    // Let go of the lock before the call, which reads properties.
    let notify = notifies().get(&client.addr()).cloned();
    if let Some(notify) = notify {
        notify();
    }
    0
}

/// Listeners for everything that can end or outdate a stream on one device, until it drops.
pub(crate) struct Listening {
    key: usize,
    to: Vec<(u32, Address)>,
}

impl Listening {
    /// Calls `notify` whenever the default device, or whether `device` is there, its rate or its
    /// channels may have changed.
    pub(crate) fn start(
        device: u32,
        way: Way,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, CoreAudioError> {
        static OWN_THREAD: Once = Once::new();
        OWN_THREAD.call_once(notify_on_its_own_thread);
        let key = NEXT_KEY.fetch_add(1, Ordering::Relaxed);
        notifies().insert(key, Arc::new(notify));
        let mut listening = Self { key, to: Vec::new() };
        for (object, address) in [
            (SYSTEM, way.default_device()),
            (device, IS_ALIVE),
            (device, NOMINAL_RATE),
            (device, way.streams()),
        ] {
            let client = ptr::without_provenance_mut(key);
            // SAFETY: the address lives through the call, which copies it, `notified` lives for
            // ever, and it takes `client` for a number.
            let status = unsafe {
                AudioObjectAddPropertyListener(object, &raw const address, notified, client)
            };
            check(status, "tell of a change of device")?;
            listening.to.push((object, address));
        }
        Ok(listening)
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        for (object, address) in &self.to {
            let client = ptr::without_provenance_mut(self.key);
            // SAFETY: as in `start`. A device that is gone refuses this, which leaves nothing to
            // remove.
            let _gone = unsafe {
                AudioObjectRemovePropertyListener(*object, &raw const *address, notified, client)
            };
        }
        let _notify = notifies().remove(&self.key);
    }
}

/// Has Core Audio call listeners on a thread of its own. Its header says it uses the main thread's
/// run loop unless told so, and Eileen's core runs none; macOS 27 uses its own thread either way.
fn notify_on_its_own_thread() {
    let none: *const c_void = ptr::null();
    let (from, size) = ((&raw const none).cast(), size_of_c::<*const c_void>());
    // SAFETY: the property is a `CFRunLoopRef`, for which null is a value it documents, read from
    // `none` during the call.
    let _as_it_was =
        unsafe { AudioObjectSetPropertyData(SYSTEM, &RUN_LOOP, 0, ptr::null(), size, from) };
}

#[cfg(test)]
mod tests {
    use std::mem::offset_of;
    use std::ptr;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::super::unit::Buffer;
    use super::{
        Address, Listening, Streams, Way, capture_delay, default_device, layout, notified, whole,
    };

    #[test]
    fn the_property_structs_are_laid_out_as_in_audio_hardware_h() {
        assert_eq!(size_of::<Address>(), 12);
        assert_eq!((size_of::<Buffer>(), offset_of!(Buffer, data)), (16, 8));
        assert_eq!((size_of::<Streams>(), offset_of!(Streams, buffers)), (8 + 16 * 16, 8));
    }

    #[test]
    fn a_rate_is_read_to_the_hertz() {
        assert_eq!(
            [44_100.0, 47_999.999, 0.0, -1.0, f64::NAN].map(whole),
            [44_100, 48_000, 0, 0, 0]
        );
    }

    #[test]
    fn a_default_device_has_a_rate_and_channels_its_own_way() {
        for way in [Way::In, Way::Out] {
            // A CI machine may have no audio device.
            let Some(device) = default_device(way).unwrap() else { continue };
            let layout = layout(device, way).unwrap();
            assert!(layout.sample_rate_hz >= 8_000 && layout.channels > 0, "{way:?}: {layout:?}");
        }
    }

    #[test]
    fn a_default_microphone_has_a_capture_delay_of_under_a_second() {
        // Read, not opened. A CI machine may have no audio device.
        let Some(device) = default_device(Way::In).unwrap() else { return };
        let rate = layout(device, Way::In).unwrap().sample_rate_hz;
        assert!(capture_delay(device).unwrap() < rate, "{rate} Hz");
        assert!(capture_delay(u32::MAX).is_err(), "no device, no delay");
    }

    #[test]
    fn a_notification_that_comes_after_its_listener_is_gone_reaches_nothing() {
        let Some(device) = default_device(Way::Out).unwrap() else { return };
        let calls = Arc::new(AtomicU32::new(0));
        let counted = Arc::clone(&calls);
        let listening = Listening::start(device, Way::Out, move || {
            counted.fetch_add(1, Ordering::Relaxed);
        })
        .unwrap();
        let client = ptr::without_provenance_mut(listening.key);
        // SAFETY: `notified` reads none of its pointers and takes `client` for a number.
        let _status = unsafe { notified(0, 0, ptr::null(), client) };
        assert!(calls.load(Ordering::Relaxed) >= 1, "while it listens");
        drop(listening);
        let before = calls.load(Ordering::Relaxed);
        // SAFETY: as above.
        let _status = unsafe { notified(0, 0, ptr::null(), client) };
        assert_eq!(calls.load(Ordering::Relaxed), before, "not after");
        assert_eq!(Arc::strong_count(&calls), 1, "what it called is freed");
    }
}
