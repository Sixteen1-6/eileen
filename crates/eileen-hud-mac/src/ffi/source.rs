//! Where a press came from, as macOS says: which process made it, which device, and what that device
//! is attached to.

use std::ffi::{CStr, c_char, c_void};
use std::mem::transmute;
use std::{iter, ptr};

use super::cf::{Owned, Ref, string, utf16};
use super::objc::Object;

/// An object of the kernel's that this process was told of, or 0.
type Port = u32;

/// `io_name_t`: a name and the zero after it.
type Name = [c_char; 128];

// IOKit/IOKitLib.h, linked by `front`.
unsafe extern "C" {
    fn IORegistryEntryIDMatching(id: u64) -> Ref;
    fn IOServiceMatching(class: *const c_char) -> Ref;
    fn IOServiceGetMatchingService(main: Port, matching: Ref) -> Port;
    fn IOObjectGetClass(object: Port, class: *mut Name) -> i32;
    fn IORegistryGetRootEntry(main: Port) -> Port;
    fn IORegistryEntryGetRegistryEntryID(entry: Port, id: *mut u64) -> i32;
    fn IORegistryEntryGetParentEntry(entry: Port, plane: *const c_char, parent: *mut Port) -> i32;
    fn IORegistryEntryCreateCFProperty(entry: Port, key: Ref, allocator: Ref, options: u32) -> Ref;
    fn IOObjectRelease(object: Port) -> i32;
}

// CoreGraphics/CGEvent.h, linked by `canvas`.
unsafe extern "C" {
    fn CGEventGetIntegerValueField(event: Object, field: u32) -> i64;
}

// dlfcn.h, in libSystem, which every process links.
unsafe extern "C" {
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
}

/// `kCGEventSourceUnixProcessID`.
const PROCESS: u32 = 41;

/// The field with the number of the device. Apple does not document it, and any program can write
/// one there.
const SENDER: u32 = 87;

/// What macOS says of where a press came from (docs/MACOS.md section 4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Source {
    /// The process that made it, or 0. The window server writes that over whatever the process wrote.
    pub(crate) pid: i64,
    /// The device whose event it carries.
    pub(crate) device: Device,
    /// The number of that device, or without its event the one that the press names, or 0.
    pub(crate) sender: u64,
    /// What has this number and all that it is attached to, by the names that they go by. It is for
    /// the log only, since a program can have a device that it made up go by any name.
    pub(crate) chain: String,
}

/// What macOS says of the device behind a press. What kind of thing has its number is not part of
/// that: the presses on a trackpad name an entry of the driver for touches, and other devices one of
/// their driver for events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Device {
    /// It is attached to the computer.
    Attached,
    /// A program made it up, or a driver did, so there is no hardware behind it.
    Virtual,
    /// Nothing has its number, or nothing any more.
    Gone,
    /// The press carries no device's event.
    Absent,
    /// This macOS does not say.
    Unknown,
}

impl Source {
    /// Where this press came from, a `CGEvent`.
    pub(super) fn of(press: Object) -> Self {
        let (device, sender) = match sender(press) {
            Ok(sender) => (Device::numbered(sender), sender),
            Err(device) => (device, field(press, SENDER).cast_unsigned()),
        };
        let chain: Vec<_> = Entry::numbered(sender)
            .into_iter()
            .flat_map(Entry::up)
            .map(|entry| entry.says())
            .collect();
        Self { pid: field(press, PROCESS), device, sender, chain: chain.join(" ") }
    }

    /// Whether it has both marks of the user's own hand: no process made it, and a device did that
    /// is attached to the computer. The second counts for nothing without the first, since any
    /// program can put the event of a real mouse on a press of its own.
    pub(crate) fn is_a_hand(&self) -> bool {
        self.pid == 0 && self.device == Device::Attached
    }
}

impl Device {
    /// The one that has this number in the kernel's registry, which gives no number out twice.
    fn numbered(id: u64) -> Self {
        let Some(entry) = Entry::numbered(id) else { return Self::Gone };
        let Some(landmarks) = Landmarks::now() else { return Self::Unknown };
        // One that goes while this looks has nothing above it any more.
        entry.numbers().map_or(Self::Gone, |chain| landmarks.tell(&chain))
    }

    /// The word for it in the log.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Attached => "attached",
            Self::Virtual => "virtual",
            Self::Gone => "gone",
            Self::Absent => "absent",
            Self::Unknown => "unknown",
        }
    }
}

/// The entries of the registry that tell what is attached to the computer, by their numbers. Names
/// would not do: an entry can have a property that `IOObjectGetClass` gives out for its class.
struct Landmarks {
    /// What all others hang on.
    root: u64,
    /// What stands in for hardware where there is none. The devices of programs hang on the first,
    /// and the driver extensions without hardware on the second.
    stand_ins: [u64; 2],
}

impl Landmarks {
    fn now() -> Option<Self> {
        // SAFETY: 0 stands for the kernel. What this gives is the caller's, or 0.
        let root = Entry::new(unsafe { IORegistryGetRootEntry(0) })?.number()?;
        let stand_in = |class| Entry::of_class(class)?.number();
        Some(Self { root, stand_ins: [stand_in(c"IOResources")?, stand_in(c"IOUserResources")?] })
    }

    /// What a device with these numbers is, from its own up to the last that it hangs on.
    fn tell(&self, chain: &[u64]) -> Device {
        if chain.last() != Some(&self.root) {
            Device::Gone
        } else if chain.iter().any(|number| self.stand_ins.contains(number)) {
            Device::Virtual
        } else {
            Device::Attached
        }
    }
}

fn field(press: Object, field: u32) -> i64 {
    // SAFETY: a `CGEvent` and the number of a field that holds an integer.
    unsafe { CGEventGetIntegerValueField(press, field) }
}

/// `CGEventCopyIOHIDEvent`, which gives the event of the device that a `CGEvent` was made from.
type CopiesEvent = unsafe extern "C" fn(Object) -> Ref;
/// `IOHIDEventGetSenderID`, which gives the number of the device that made such an event.
type Sender = unsafe extern "C" fn(Ref) -> u64;

/// The number of the device whose event this press carries, or what there is to say without one.
fn sender(press: Object) -> Result<u64, Device> {
    let (copies_event, sender) = asks().ok_or(Device::Unknown)?;
    // SAFETY: a `CGEvent`. What this gives is the caller's, or null.
    let event = Owned::new(unsafe { copies_event(press) }).ok_or(Device::Absent)?;
    // SAFETY: the event of a device.
    Ok(unsafe { sender(event.as_ptr()) })
}

/// Apple documents neither, so they are looked for by their names, and a macOS may be without them.
fn asks() -> Option<(CopiesEvent, Sender)> {
    /// `RTLD_DEFAULT`: in every library that the process has loaded.
    const ANYWHERE: *mut c_void = ptr::without_provenance_mut(usize::MAX - 1);
    // SAFETY: a handle of the header's and a C string.
    let copies_event = unsafe { dlsym(ANYWHERE, c"CGEventCopyIOHIDEvent".as_ptr()) };
    // SAFETY: as above.
    let sender = unsafe { dlsym(ANYWHERE, c"IOHIDEventGetSenderID".as_ptr()) };
    // SAFETY: null, or the function of this name, which has this type wherever it is declared.
    let copies_event = unsafe { transmute::<*mut c_void, Option<CopiesEvent>>(copies_event) };
    // SAFETY: as above.
    let sender = unsafe { transmute::<*mut c_void, Option<Sender>>(sender) };
    copies_event.zip(sender)
}

/// An entry of the kernel's registry of what is attached, given back when this goes.
struct Entry(Port);

impl Entry {
    /// Takes over the reference to an entry, or `None` for 0.
    const fn new(port: Port) -> Option<Self> {
        if port == 0 { None } else { Some(Self(port)) }
    }

    fn numbered(id: u64) -> Option<Self> {
        // SAFETY: any number. What this gives is the caller's, or null.
        Self::matching(unsafe { IORegistryEntryIDMatching(id) })
    }

    /// The first of this class.
    fn of_class(class: &CStr) -> Option<Self> {
        // SAFETY: the name of a class. What this gives is the caller's, or null.
        Self::matching(unsafe { IOServiceMatching(class.as_ptr()) })
    }

    /// The first that this dictionary is for. It takes over the reference to that, or null.
    fn matching(dictionary: Ref) -> Option<Self> {
        if dictionary.is_null() {
            return None;
        }
        // SAFETY: 0 stands for the kernel. The function gives the dictionary back, and what it gives
        // is the caller's, or 0.
        Self::new(unsafe { IOServiceGetMatchingService(0, dictionary) })
    }

    fn number(&self) -> Option<u64> {
        let mut number = 0;
        // SAFETY: an entry, and room for a number.
        let error = unsafe { IORegistryEntryGetRegistryEntryID(self.0, &raw mut number) };
        (error == 0).then_some(number)
    }

    /// The numbers from its own up to the last that it hangs on, or `None` when one could not be read.
    fn numbers(self) -> Option<Vec<u64>> {
        self.up().map(|entry| entry.number()).collect()
    }

    /// It and all that it hangs on.
    fn up(self) -> impl Iterator<Item = Self> {
        /// More than any device hangs on.
        const MOST: usize = 64;
        iter::successors(Some(self), Self::above).take(MOST)
    }

    fn above(&self) -> Option<Self> {
        let mut parent = 0;
        // SAFETY: an entry, the name of a plane of the registry's, and room for an entry, which is
        // the caller's then.
        let error = unsafe {
            IORegistryEntryGetParentEntry(self.0, c"IOService".as_ptr(), &raw mut parent)
        };
        Self::new(parent).filter(|_| error == 0)
    }

    /// The class that it goes by. A program's connection to the kernel has the program behind it.
    fn says(&self) -> String {
        let mut name: Name = [0; 128];
        // SAFETY: an entry, and room for a name.
        let error = unsafe { IOObjectGetClass(self.0, &raw mut name) };
        let name = name.map(c_char::cast_unsigned);
        let name = CStr::from_bytes_until_nul(&name).ok().filter(|_| error == 0);
        let name = name.unwrap_or(c"?").to_string_lossy();
        self.opened_by().map_or_else(|| name.to_string(), |program| format!("{name}[{program}]"))
    }

    /// The program that opened it, as the kernel notes it down, such as `pid 312, bluetoothd`.
    fn opened_by(&self) -> Option<String> {
        let key = string(&utf16("IOUserClientCreator"))?;
        // SAFETY: an entry and a string. What this gives is the caller's, or null.
        let program = Owned::new(unsafe {
            IORegistryEntryCreateCFProperty(self.0, key.as_ptr(), ptr::null(), 0)
        })?;
        program.value().text()
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        // SAFETY: the reference that this holds, given back once.
        unsafe { IOObjectRelease(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // IOKit/IOKitLib.h.
    unsafe extern "C" {
        fn IOServiceGetMatchingServices(main: Port, matching: Ref, found: *mut Port) -> i32;
        fn IOIteratorNext(iterator: Port) -> Port;
    }

    // CoreGraphics/CGEvent.h.
    unsafe extern "C" {
        fn CGEventCreate(source: Ref) -> Ref;
        fn CGEventSetIntegerValueField(event: Object, field: u32, value: i64);
    }

    /// The numbers of all that presses name for their device: that of a trackpad, and the others.
    fn for_input() -> Vec<u64> {
        [c"AppleMultitouchDevice", c"IOHIDEventService"].into_iter().flat_map(of_class).collect()
    }

    fn of_class(class: &CStr) -> Vec<u64> {
        // SAFETY: the name of a class. What this gives is the caller's, or null.
        let matching = unsafe { IOServiceMatching(class.as_ptr()) };
        assert!(!matching.is_null());
        let mut found = 0;
        // SAFETY: as in `Entry::matching`, and room for an iterator.
        assert_eq!(unsafe { IOServiceGetMatchingServices(0, matching, &raw mut found) }, 0);
        // It is 0 where there is none, as of trackpads on GitHub's Macs.
        let Some(found) = Entry::new(found) else { return Vec::new() };
        // SAFETY: an iterator. What this gives is the caller's, or 0 at the end.
        iter::from_fn(|| Entry::new(unsafe { IOIteratorNext(found.0) }))
            .map(|entry| entry.number().unwrap())
            .collect()
    }

    /// Every Mac has something for input, GitHub's too, where the machine around it plays the
    /// keyboard and the mouse. Some may be made up, as an app for that has it.
    #[test]
    fn what_is_attached_is_found_by_its_number() {
        let found: Vec<_> = for_input().into_iter().map(Device::numbered).collect();
        assert!(found.contains(&Device::Attached), "{found:?}");
        let there = |device: &Device| matches!(device, Device::Attached | Device::Virtual);
        assert!(found.iter().all(there), "{found:?}");
    }

    #[test]
    fn a_number_that_nothing_has_is_no_device() {
        for id in [0, 1, u64::MAX] {
            assert_eq!(Device::numbered(id), Device::Gone, "{id:x}");
        }
    }

    /// The kernel has what programs make up hang on `IOHIDResource`, which every Mac has. No test may
    /// make up a device itself.
    #[test]
    fn what_programs_make_up_hangs_on_no_hardware() {
        let landmarks = Landmarks::now().unwrap();
        for (class, device) in [
            (c"IOHIDResource", Device::Virtual),
            (c"IOUserResources", Device::Virtual),
            (c"IOPlatformExpertDevice", Device::Attached),
        ] {
            let chain = Entry::of_class(class).unwrap().numbers().unwrap();
            assert_eq!(landmarks.tell(&chain), device, "{class:?} {chain:x?}");
        }
    }

    #[test]
    fn what_hangs_on_the_computer_no_more_is_gone() {
        let landmarks = Landmarks { root: 1, stand_ins: [3, 4] };
        for (chain, device) in [
            (&[9, 8, 2, 1][..], Device::Attached),
            (&[9, 8, 3, 2, 1], Device::Virtual),
            (&[9, 8, 4, 2, 1], Device::Virtual),
            (&[9, 8, 2], Device::Gone),
            (&[9, 3], Device::Gone),
            (&[], Device::Gone),
        ] {
            assert_eq!(landmarks.tell(chain), device, "{chain:?}");
        }
    }

    /// Any program can write the number of a real device on its press. The log shows it then.
    #[test]
    fn a_number_on_a_press_makes_no_device_of_it() {
        // SAFETY: null stands for no source. What this gives is the caller's, or null.
        let event = Owned::new(unsafe { CGEventCreate(ptr::null()) }).unwrap();
        let press = event.as_ptr().cast_mut();
        let source = Source::of(press);
        assert_eq!((source.device, source.sender, source.chain.as_str()), (Device::Absent, 0, ""));

        let real = for_input()[0];
        // SAFETY: a `CGEvent` and the number of a field that holds an integer.
        unsafe { CGEventSetIntegerValueField(press, SENDER, real.cast_signed()) };
        let source = Source::of(press);
        assert_eq!((source.device, source.sender), (Device::Absent, real));
        assert!(source.chain.contains(" IOPlatformExpertDevice "), "{}", source.chain);
    }

    #[test]
    fn a_hand_needs_a_device_and_no_process() {
        let is_a_hand =
            |pid, device| Source { pid, device, sender: 0, chain: String::new() }.is_a_hand();
        assert!(is_a_hand(0, Device::Attached));
        assert!(!is_a_hand(1, Device::Attached));
        let others = [Device::Virtual, Device::Gone, Device::Absent, Device::Unknown];
        assert!(!others.into_iter().any(|device| is_a_hand(0, device)));
    }
}
