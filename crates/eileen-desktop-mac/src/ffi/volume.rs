//! The device that the Mac's sound goes to, with its level and its mute.

use std::ffi::c_void;
use std::ptr;

use eileen_platform::PlatformError;

/// `AudioObjectPropertyAddress`.
#[repr(C)]
struct Address {
    selector: u32,
    scope: u32,
    element: u32,
}

// CoreAudio/AudioHardware.h.
#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectHasProperty(object: u32, address: *const Address) -> u8;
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
}

const fn code(text: [u8; 4]) -> u32 {
    u32::from_be_bytes(text)
}

/// `kAudioObjectSystemObject`, with the device that apps play through unless they choose another one.
const SYSTEM: u32 = 1;
const DEFAULT_OUTPUT: Address =
    Address { selector: code(*b"dOut"), scope: code(*b"glob"), element: 0 };

const fn of_output(selector: [u8; 4]) -> Address {
    Address { selector: code(selector), scope: code(*b"outp"), element: 0 }
}

/// `kAudioHardwareServiceDeviceProperty_VirtualMainVolume`, from 0 to 1: the level that the keyboard's
/// keys and System Settings change, over all of the device's channels.
const LEVEL: Address = of_output(*b"vmvc");
/// `kAudioDevicePropertyMute`, 0 or 1.
const MUTE: Address = of_output(*b"mute");

/// A C value of four bytes, of which every bit pattern is a value.
trait Plain: Default {}
impl Plain for u32 {}
impl Plain for f32 {}

const FOUR_BYTES: u32 = 4;

/// The device that the sound goes to now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Output(u32);

impl Output {
    /// The one that it goes to by default, or nothing on a Mac without any.
    pub(crate) fn current() -> Result<Option<Self>, PlatformError> {
        let device = read::<u32>(SYSTEM, &DEFAULT_OUTPUT)?;
        Ok((device != 0).then_some(Self(device)))
    }

    /// Its level, from 0 to 1, or nothing when it has none of its own, as a screen's speakers can.
    pub(crate) fn level(self) -> Result<Option<f32>, PlatformError> {
        self.read(&LEVEL)
    }

    /// Whether it is muted, or nothing when it cannot be.
    pub(crate) fn is_muted(self) -> Result<Option<bool>, PlatformError> {
        Ok(self.read::<u32>(&MUTE)?.map(|muted| muted != 0))
    }

    pub(crate) fn set_level(self, level: f32) -> Result<(), PlatformError> {
        write(self.0, &LEVEL, &level)
    }

    pub(crate) fn set_muted(self, muted: bool) -> Result<(), PlatformError> {
        write(self.0, &MUTE, &u32::from(muted))
    }

    fn read<T: Plain>(self, address: &Address) -> Result<Option<T>, PlatformError> {
        // SAFETY: any number, for which there need not be a device, and an address that lives until
        // this is over.
        let is_there = unsafe { AudioObjectHasProperty(self.0, address) } != 0;
        if is_there { read(self.0, address).map(Some) } else { Ok(None) }
    }
}

fn read<T: Plain>(object: u32, address: &Address) -> Result<T, PlatformError> {
    let mut value = T::default();
    let mut size = FOUR_BYTES;
    let (room, into) = (&raw mut size, (&raw mut value).cast());
    // SAFETY: `size` bytes to write a value of this type to, and none of these takes a qualifier.
    let status = unsafe { AudioObjectGetPropertyData(object, address, 0, ptr::null(), room, into) };
    check("AudioObjectGetPropertyData", status)?;
    Ok(value)
}

fn write<T: Plain>(object: u32, address: &Address, value: &T) -> Result<(), PlatformError> {
    let from = (&raw const *value).cast();
    // SAFETY: as many bytes as it is told, of a value of this type, and no qualifier.
    let status =
        unsafe { AudioObjectSetPropertyData(object, address, 0, ptr::null(), FOUR_BYTES, from) };
    check("AudioObjectSetPropertyData", status)
}

fn check(call: &'static str, status: i32) -> Result<(), PlatformError> {
    if status == 0 { Ok(()) } else { Err(PlatformError::Os { call, code: status.into() }) }
}
