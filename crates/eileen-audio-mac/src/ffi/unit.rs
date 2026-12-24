//! An AUHAL unit (`kAudioUnitSubType_HALOutput`): one device's audio, one way, through a callback
//! on the device's real-time thread.
//!
//! The callbacks here allocate, free, lock, wait and log nothing: a captured buffer is rendered
//! into room made at the open, and one that does not fit, or that the unit refuses to render, is
//! dropped. A device that keeps doing that gives nobody a buffer, which whoever counts them sees.
//!
//! A panic in the closure a callback calls is caught there: one that reached the frameworks' C
//! would end the whole process. That closure is not called again, so the stream gives or takes no
//! more buffers and whoever counts them opens another.

use std::ffi::c_void;
use std::panic::{self, AssertUnwindSafe};
use std::ptr::{self, NonNull};
use std::slice;

use super::hal::Way;
use super::{check, code, size_of_c};
use crate::{CoreAudioError, Layout};

/// `AudioComponentDescription`.
#[repr(C)]
struct Description {
    kind: u32,
    subtype: u32,
    manufacturer: u32,
    flags: u32,
    flags_mask: u32,
}

const AUHAL: Description = Description {
    kind: code(*b"auou"),
    subtype: code(*b"ahal"),
    manufacturer: code(*b"appl"),
    flags: 0,
    flags_mask: 0,
};

/// `AudioStreamBasicDescription`.
#[repr(C)]
struct Format {
    sample_rate: f64,
    codec: u32,
    flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels: u32,
    bits_per_channel: u32,
    reserved: u32,
}

impl Format {
    /// Interleaved native `f32`.
    fn of(layout: Layout) -> Self {
        let bytes_per_frame = layout.channels.saturating_mul(SAMPLE_BYTES);
        Self {
            sample_rate: f64::from(layout.sample_rate_hz),
            codec: code(*b"lpcm"),
            // `kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked`.
            flags: 1 | 8,
            bytes_per_packet: bytes_per_frame,
            frames_per_packet: 1,
            bytes_per_frame,
            channels: layout.channels,
            bits_per_channel: 32,
            reserved: 0,
        }
    }
}

const SAMPLE_BYTES: u32 = 4;

/// `AudioBuffer`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(super) struct Buffer {
    pub(super) channels: u32,
    bytes: u32,
    pub(super) data: *mut c_void,
}

impl Default for Buffer {
    fn default() -> Self {
        Self { channels: 0, bytes: 0, data: ptr::null_mut() }
    }
}

/// An `AudioBufferList` of one buffer, which is all that interleaved audio has.
#[repr(C)]
struct BufferList {
    count: u32,
    buffer: Buffer,
}

type Callback = unsafe extern "C" fn(
    side: *mut c_void,
    flags: *mut u32,
    stamp: *const c_void,
    bus: u32,
    frames: u32,
    data: *mut BufferList,
) -> i32;

/// `AURenderCallbackStruct`.
#[repr(C)]
struct Connection {
    callback: Callback,
    side: *mut c_void,
}

// AudioToolbox/AudioComponent.h, AudioUnitProperties.h, AUComponent.h and AudioOutputUnit.h.
#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioComponentFindNext(after: *mut c_void, wanted: *const Description) -> *mut c_void;
    fn AudioComponentInstanceNew(component: *mut c_void, instance: *mut *mut c_void) -> i32;
    fn AudioComponentInstanceDispose(instance: *mut c_void) -> i32;
    fn AudioUnitSetProperty(
        unit: *mut c_void,
        property: u32,
        scope: u32,
        element: u32,
        data: *const c_void,
        size: u32,
    ) -> i32;
    fn AudioUnitInitialize(unit: *mut c_void) -> i32;
    fn AudioUnitUninitialize(unit: *mut c_void) -> i32;
    fn AudioOutputUnitStart(unit: *mut c_void) -> i32;
    fn AudioOutputUnitStop(unit: *mut c_void) -> i32;
    fn AudioUnitRender(
        unit: *mut c_void,
        flags: *mut u32,
        stamp: *const c_void,
        bus: u32,
        frames: u32,
        data: *mut BufferList,
    ) -> i32;
}

/// `kAudioUnitProperty_StreamFormat`.
const STREAM_FORMAT: u32 = 8;
/// `kAudioUnitProperty_SetRenderCallback`.
const RENDER_CALLBACK: u32 = 23;
/// `kAudioOutputUnitProperty_CurrentDevice`.
const CURRENT_DEVICE: u32 = 2_000;
/// `kAudioOutputUnitProperty_EnableIO`.
const ENABLE_IO: u32 = 2_003;
/// `kAudioOutputUnitProperty_SetInputCallback`.
const INPUT_CALLBACK: u32 = 2_005;

/// The scopes of a unit's properties.
const GLOBAL: u32 = 0;
const INPUT: u32 = 1;
const OUTPUT: u32 = 2;

/// An AUHAL unit's two elements: it plays through the first and captures through the second.
const PLAYS: u32 = 0;
const CAPTURES: u32 = 1;

/// The most frames taken in one captured buffer: 85 ms at 48 kHz. A device gives 512 unless
/// something asked for others, and the unit refuses more than the device's own number.
const MOST_FRAMES: u32 = 4_096;

/// Takes each captured buffer.
type Take = Box<dyn FnMut(&[f32]) + Send>;
/// Fills each buffer to be played.
type Fill = Box<dyn FnMut(&mut [f32]) + Send>;

/// What the audio thread of a unit that captures has.
pub(crate) struct Heard {
    instance: *mut c_void,
    channels: u32,
    room: Box<[f32]>,
    take: Take,
    /// `take` panicked once.
    broken: bool,
}

/// What the audio thread of a unit that plays has.
pub(crate) struct Played {
    fill: Fill,
    /// `fill` panicked once.
    broken: bool,
}

/// Runs `call` unless one panicked before, and catches a panic, which leaves `broken` set; whether
/// it ran to its end. Catching costs nothing while nothing panics.
fn shielded(broken: &mut bool, call: impl FnOnce()) -> bool {
    if !*broken {
        *broken = panic::catch_unwind(AssertUnwindSafe(call)).is_err();
        return !*broken;
    }
    false
}

/// An AUHAL unit and its audio thread's side, `S`. Dropping it stops the device, ends the callback
/// for good and frees `S`.
pub(crate) struct Unit<S> {
    instance: NonNull<c_void>,
    /// Freed once the unit is, since only the unit's callback uses it.
    side: Option<NonNull<S>>,
}

impl Unit<Heard> {
    /// A unit that gives `take` what `device` captures, interleaved in `layout`, whose rate must
    /// be the device's own: AUHAL converts none on the way in.
    pub(crate) fn capturing(
        device: u32,
        layout: Layout,
        take: Take,
    ) -> Result<Self, CoreAudioError> {
        let mut unit = Self::new(device, Way::In)?;
        unit.set(STREAM_FORMAT, OUTPUT, CAPTURES, &Format::of(layout), "take the format")?;
        let samples = usize::try_from(MOST_FRAMES.saturating_mul(layout.channels)).unwrap_or(0);
        let room = vec![0.0; samples].into_boxed_slice();
        let instance = unit.instance.as_ptr();
        let side = Heard { instance, channels: layout.channels, room, take, broken: false };
        unit.connect(side, heard, INPUT_CALLBACK, GLOBAL)?;
        Ok(unit)
    }
}

impl Unit<Played> {
    /// A unit that plays on `device` what `fill` gives, interleaved in `layout`, which the unit
    /// converts to the device's own rate and channels.
    pub(crate) fn playing(device: u32, layout: Layout, fill: Fill) -> Result<Self, CoreAudioError> {
        let mut unit = Self::new(device, Way::Out)?;
        unit.set(STREAM_FORMAT, INPUT, PLAYS, &Format::of(layout), "take the format")?;
        unit.connect(Played { fill, broken: false }, played, RENDER_CALLBACK, INPUT)?;
        Ok(unit)
    }
}

impl<S> Unit<S> {
    /// A unit on `device` for one way only: with the other closed, speakers never open the
    /// microphone of a headset that is both, nor the other way round.
    fn new(device: u32, way: Way) -> Result<Self, CoreAudioError> {
        // SAFETY: a null start begins at the first component, and the description is a constant.
        let component = unsafe { AudioComponentFindNext(ptr::null_mut(), &AUHAL) };
        let mut instance = ptr::null_mut();
        // SAFETY: a null component is refused with an error, and `instance` outlives the call.
        let status = unsafe { AudioComponentInstanceNew(component, &raw mut instance) };
        check(status, "make an audio unit")?;
        let instance = NonNull::new(instance).ok_or(CoreAudioError::NoDevice)?;
        let unit = Self { instance, side: None };
        let (captures, plays) = (u32::from(way == Way::In), u32::from(way == Way::Out));
        unit.set(ENABLE_IO, INPUT, CAPTURES, &captures, "open the way in or keep it closed")?;
        unit.set(ENABLE_IO, OUTPUT, PLAYS, &plays, "open the way out or keep it closed")?;
        unit.set(CURRENT_DEVICE, GLOBAL, 0, &device, "take the device")?;
        Ok(unit)
    }

    /// Sets a property, whose type in the header `T` is.
    fn set<T>(
        &self,
        property: u32,
        scope: u32,
        element: u32,
        value: &T,
        step: &'static str,
    ) -> Result<(), CoreAudioError> {
        let (unit, value) = (self.instance.as_ptr(), ptr::from_ref(value).cast());
        // SAFETY: the unit lives until this value drops, and the call copies the `size_of::<T>()`
        // bytes behind `value`, which outlives it.
        let status = unsafe {
            AudioUnitSetProperty(unit, property, scope, element, value, size_of_c::<T>())
        };
        check(status, step)
    }

    /// Gives the unit its callback and makes it ready to start.
    fn connect(
        &mut self,
        side: S,
        callback: Callback,
        property: u32,
        scope: u32,
    ) -> Result<(), CoreAudioError> {
        let side = NonNull::from(Box::leak(Box::new(side)));
        // From here on this value's drop frees it.
        self.side = Some(side);
        let connection = Connection { callback, side: side.as_ptr().cast() };
        self.set(property, scope, 0, &connection, "take the callback")?;
        // SAFETY: the unit lives until this value drops.
        let status = unsafe { AudioUnitInitialize(self.instance.as_ptr()) };
        check(status, "get ready")
    }

    /// Starts the device.
    pub(crate) fn start(&self) -> Result<(), CoreAudioError> {
        // SAFETY: the unit lives until this value drops.
        let status = unsafe { AudioOutputUnitStart(self.instance.as_ptr()) };
        check(status, "start")
    }
}

impl<S> Drop for Unit<S> {
    fn drop(&mut self) {
        let unit = self.instance.as_ptr();
        // SAFETY: the unit is there until it is disposed of below. A device that is gone refuses
        // this and the next, and its unit goes all the same.
        let _gone = unsafe { AudioOutputUnitStop(unit) };
        // SAFETY: as above.
        let _gone = unsafe { AudioUnitUninitialize(unit) };
        // SAFETY: as above, and nothing uses the unit after this.
        let disposed = unsafe { AudioComponentInstanceDispose(unit) };
        let Some(side) = self.side.take() else { return };
        if disposed == 0 {
            // SAFETY: `side` came from a box in `connect`, and the unit whose callback used it is
            // gone. A unit that could not be disposed of keeps it: a leak, not a use after free.
            drop(unsafe { Box::from_raw(side.as_ptr()) });
        }
    }
}

/// The input callback: renders the buffer the device has ready and hands it on.
unsafe extern "C" fn heard(
    side: *mut c_void,
    flags: *mut u32,
    stamp: *const c_void,
    bus: u32,
    frames: u32,
    _: *mut BufferList,
) -> i32 {
    // SAFETY: `side` is the `Heard` that `connect` gave the unit, freed only once the unit is
    // gone, and only this callback uses it, on one thread at a time.
    let Heard { instance, channels, room, take, broken } = unsafe { &mut *side.cast::<Heard>() };
    let samples = frames.saturating_mul(*channels);
    let Some(room) = usize::try_from(samples).ok().and_then(|samples| room.get_mut(..samples))
    else {
        return 0;
    };
    let bytes = samples.saturating_mul(SAMPLE_BYTES);
    let data = room.as_mut_ptr().cast();
    let mut list = BufferList { count: 1, buffer: Buffer { channels: *channels, bytes, data } };
    // SAFETY: the unit is alive, since it is calling this; the flags, stamp and bus are the ones it
    // passed; and `list` has room for `frames` frames of the format set at the open.
    let status = unsafe { AudioUnitRender(*instance, flags, stamp, bus, frames, &raw mut list) };
    if status == 0 {
        let _whole = shielded(broken, || take(room));
    }
    status
}

/// The render callback: has the buffer the device plays next filled.
unsafe extern "C" fn played(
    side: *mut c_void,
    _: *mut u32,
    _: *const c_void,
    _: u32,
    _: u32,
    data: *mut BufferList,
) -> i32 {
    // SAFETY: `side` is the `Played` that `connect` gave the unit, freed only once the unit is
    // gone, and only this callback uses it, on one thread at a time.
    let Played { fill, broken } = unsafe { &mut *side.cast::<Played>() };
    // SAFETY: the unit passes a buffer list that is its own for the length of this call, with one
    // buffer, as the interleaved format set at the open has.
    let Some(BufferList { count: 1, buffer }) = (unsafe { data.as_ref() }) else { return 0 };
    let samples = usize::try_from(buffer.bytes / SAMPLE_BYTES).unwrap_or(0);
    let data = buffer.data.cast::<f32>();
    if !data.is_null() && data.is_aligned() {
        // SAFETY: `data` is not null, is aligned, holds `bytes` bytes, and is this callback's to
        // write until it returns.
        let out = unsafe { slice::from_raw_parts_mut(data, samples) };
        if !shielded(broken, || fill(out)) {
            out.fill(0.0);
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use std::ffi::c_void;
    use std::mem::offset_of;
    use std::ptr;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::{
        Buffer, BufferList, Connection, Description, Format, Heard, Played, heard, played,
    };
    use crate::Layout;

    #[test]
    fn the_unit_structs_are_laid_out_as_in_the_headers() {
        assert_eq!((size_of::<Format>(), offset_of!(Format, bits_per_channel)), (40, 32));
        assert_eq!((size_of::<Description>(), size_of::<Connection>()), (20, 16));
        assert_eq!((size_of::<BufferList>(), offset_of!(BufferList, buffer)), (24, 8));
        let stereo = Format::of(Layout { sample_rate_hz: 48_000, channels: 2 });
        // `kAudioFormatFlagsNativeFloatPacked`, in frames of two samples.
        assert_eq!((stereo.flags, stereo.bytes_per_frame, stereo.bytes_per_packet), (9, 8, 8));
    }

    #[test]
    fn a_captured_buffer_with_no_room_is_dropped_before_it_is_rendered() {
        let taken = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&taken);
        let mut side = Heard {
            // Rendering would fail on it, with an error in place of the zero below.
            instance: ptr::null_mut(),
            channels: 2,
            room: vec![0.0; 8].into_boxed_slice(),
            take: Box::new(move |buffer| {
                count.fetch_add(buffer.len(), Ordering::Relaxed);
            }),
            broken: false,
        };
        let side: *mut c_void = (&raw mut side).cast();
        for (frames, renders) in [(5, false), (u32::MAX, false), (4, true)] {
            // SAFETY: `side` is a `Heard` nothing else uses, and a render of a null unit is
            // refused before it reads its pointers.
            let status =
                unsafe { heard(side, ptr::null_mut(), ptr::null(), 1, frames, ptr::null_mut()) };
            assert_eq!(status != 0, renders, "{frames} frames");
        }
        assert_eq!(taken.load(Ordering::Relaxed), 0, "a refused render gives nothing");
    }

    #[test]
    fn a_played_buffer_is_filled_whole_and_a_missing_one_is_left() {
        let mut side = Played { fill: Box::new(|out| out.fill(0.5)), broken: false };
        let side: *mut c_void = (&raw mut side).cast();
        let mut out = [0.0_f32; 6];
        let play = |list: *mut BufferList| {
            // SAFETY: `side` is a `Played` nothing else uses, and `list` is null or lives on.
            unsafe { played(side, ptr::null_mut(), ptr::null(), 0, 2, list) }
        };
        let data = out.as_mut_ptr().cast();
        let mut list = BufferList { count: 1, buffer: Buffer { channels: 2, bytes: 16, data } };
        assert_eq!(play(&raw mut list), 0);
        list.buffer.data = ptr::null_mut();
        assert_eq!((play(&raw mut list), play(ptr::null_mut())), (0, 0));
        let filled = [0.5_f32, 0.5, 0.5, 0.5, 0.0, 0.0];
        assert_eq!(out.map(f32::to_bits), filled.map(f32::to_bits));
    }

    #[test]
    fn a_panicking_callback_is_caught_plays_silence_and_is_not_called_again() {
        let calls = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&calls);
        let fill = Box::new(move |out: &mut [f32]| {
            count.fetch_add(1, Ordering::Relaxed);
            out.fill(0.5);
            panic!("a bug in the component");
        });
        let mut side = Played { fill, broken: false };
        let side: *mut c_void = (&raw mut side).cast();
        let mut out = [1.0_f32; 4];
        let data = out.as_mut_ptr().cast();
        let mut list = BufferList { count: 1, buffer: Buffer { channels: 2, bytes: 16, data } };
        for _ in 0..2 {
            // SAFETY: `side` is a `Played` nothing else uses, and `list` lives on. Without the
            // catch the panic would reach C and abort the test binary.
            let status = unsafe { played(side, ptr::null_mut(), ptr::null(), 0, 2, &raw mut list) };
            assert_eq!(status, 0);
            assert_eq!(out.map(f32::to_bits), [0.0_f32; 4].map(f32::to_bits), "silence");
            out.fill(1.0);
        }
        assert_eq!(calls.load(Ordering::Relaxed), 1, "a callback that panicked is left alone");
    }
}
