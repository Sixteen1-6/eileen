//! Core Foundation, whose objects Core Graphics and Core Text make and take: one reference to an
//! object, what the arrays and dictionaries of a system's answer hold, and a text with the
//! attributes it is laid out with.

use std::ffi::{CStr, c_char, c_void};
use std::marker::PhantomData;
use std::ptr::{self, NonNull};

/// A `CFTypeRef`, or a pointer to an object of one of its kinds.
pub(super) type Ref = *const c_void;

/// A dictionary's callbacks, of which this crate needs only the addresses.
type Callbacks = [usize; 5];

// CoreFoundation/CFBase.h, CFString.h, CFNumber.h, CFArray.h, CFDictionary.h and
// CFAttributedString.h.
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeDictionaryKeyCallBacks: Callbacks;
    static kCFTypeDictionaryValueCallBacks: Callbacks;
    fn CFRelease(object: Ref);
    fn CFGetTypeID(object: Ref) -> usize;
    fn CFEqual(one: Ref, other: Ref) -> u8;
    fn CFStringCreateWithCharacters(allocator: Ref, characters: *const u16, count: isize) -> Ref;
    fn CFStringGetTypeID() -> usize;
    fn CFStringGetCString(string: Ref, text: *mut c_char, room: isize, encoding: u32) -> u8;
    fn CFNumberGetTypeID() -> usize;
    fn CFNumberGetValue(number: Ref, kind: isize, value: *mut f64) -> u8;
    fn CFArrayGetTypeID() -> usize;
    fn CFArrayGetCount(array: Ref) -> isize;
    fn CFArrayGetValueAtIndex(array: Ref, index: isize) -> Ref;
    fn CFDictionaryGetTypeID() -> usize;
    fn CFDictionaryGetValue(dictionary: Ref, key: Ref) -> Ref;
    fn CFDictionaryCreate(
        allocator: Ref,
        keys: *const Ref,
        values: *const Ref,
        count: isize,
        key_callbacks: *const Callbacks,
        value_callbacks: *const Callbacks,
    ) -> Ref;
    fn CFAttributedStringCreate(allocator: Ref, string: Ref, attributes: Ref) -> Ref;
}

/// One reference to an object, given back when this goes.
pub(super) struct Owned(NonNull<c_void>);

impl Owned {
    /// Takes over the reference that a `Create` or a `Copy` function gave, or `None` for null.
    pub(super) const fn new(object: Ref) -> Option<Self> {
        match NonNull::new(object.cast_mut()) {
            Some(object) => Some(Self(object)),
            None => None,
        }
    }

    pub(super) const fn as_ptr(&self) -> Ref {
        self.0.as_ptr()
    }

    /// The object, to look at while this holds it.
    pub(super) const fn value(&self) -> Value<'_> {
        Value(self.0, PhantomData)
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the reference that this holds, given back once.
        unsafe { CFRelease(self.as_ptr()) };
    }
}

/// An object, or one inside it, for as long as the reference to the first is held. It may be of any
/// kind: a question that is not for its kind has no answer.
#[derive(Clone, Copy)]
pub(super) struct Value<'a>(NonNull<c_void>, PhantomData<&'a Owned>);

impl Value<'_> {
    /// What the array holds, in order.
    pub(super) fn items(self) -> impl Iterator<Item = Self> {
        // SAFETY: it takes nothing.
        let count = if self.kind() == unsafe { CFArrayGetTypeID() } {
            // SAFETY: an array.
            unsafe { CFArrayGetCount(self.0.as_ptr()) }
        } else {
            0
        };
        (0..count).filter_map(move |nth| {
            // SAFETY: the array, which holds more than `nth` objects and does not change.
            self.inside(unsafe { CFArrayGetValueAtIndex(self.0.as_ptr(), nth) })
        })
    }

    /// What the dictionary has under this name.
    pub(super) fn get(self, name: &str) -> Option<Self> {
        self.under(string(&utf16(name))?.value())
    }

    /// What the dictionary has under this key.
    pub(super) fn under(self, key: Value<'_>) -> Option<Self> {
        // SAFETY: it takes nothing.
        if self.kind() != unsafe { CFDictionaryGetTypeID() } {
            return None;
        }
        // SAFETY: a dictionary, whose keys and values are objects, and an object.
        self.inside(unsafe { CFDictionaryGetValue(self.0.as_ptr(), key.0.as_ptr()) })
    }

    /// Whether it is this text.
    pub(super) fn is(self, text: &str) -> bool {
        string(&utf16(text)).is_some_and(|text| {
            // SAFETY: two objects of any kind.
            unsafe { CFEqual(self.0.as_ptr(), text.as_ptr()) != 0 }
        })
    }

    /// A short text: one of more than 127 bytes has no answer either.
    pub(super) fn text(self) -> Option<String> {
        /// `kCFStringEncodingUTF8`.
        const UTF8: u32 = 0x0800_0100;
        // SAFETY: it takes nothing.
        if self.kind() != unsafe { CFStringGetTypeID() } {
            return None;
        }
        let mut text = [0_u8; 128];
        let room = isize::try_from(text.len()).ok()?;
        let start = text.as_mut_ptr().cast();
        // SAFETY: a string, and room for so many bytes with a zero at the end.
        let fits = unsafe { CFStringGetCString(self.0.as_ptr(), start, room, UTF8) } != 0;
        let text = CStr::from_bytes_until_nul(&text).ok().filter(|_| fits)?;
        Some(text.to_string_lossy().into_owned())
    }

    pub(super) fn number(self) -> Option<f64> {
        /// `kCFNumberDoubleType`.
        const DOUBLE: isize = 13;
        // SAFETY: it takes nothing.
        if self.kind() != unsafe { CFNumberGetTypeID() } {
            return None;
        }
        let mut number = 0.0;
        // SAFETY: a number, and room for one of this type.
        let same = unsafe { CFNumberGetValue(self.0.as_ptr(), DOUBLE, &raw mut number) } != 0;
        same.then_some(number)
    }

    fn kind(self) -> usize {
        // SAFETY: an object.
        unsafe { CFGetTypeID(self.0.as_ptr()) }
    }

    /// An object that this one holds, or `None` for null.
    const fn inside(self, object: Ref) -> Option<Self> {
        match NonNull::new(object.cast_mut()) {
            Some(object) => Some(Self(object, self.1)),
            None => None,
        }
    }
}

/// A dictionary of these keys and values, which it keeps references to.
pub(super) fn dictionary<const N: usize>(entries: [(Ref, Ref); N]) -> Option<Owned> {
    let (keys, values) = (entries.map(|(key, _)| key), entries.map(|(_, value)| value));
    let count = isize::try_from(N).ok()?;
    let for_keys = &raw const kCFTypeDictionaryKeyCallBacks;
    let for_values = &raw const kCFTypeDictionaryValueCallBacks;
    // SAFETY: `count` keys and as many values, each an object, which these callbacks are for.
    Owned::new(unsafe {
        CFDictionaryCreate(ptr::null(), keys.as_ptr(), values.as_ptr(), count, for_keys, for_values)
    })
}

pub(super) fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// A text of these UTF-16 units.
pub(super) fn string(text: &[u16]) -> Option<Owned> {
    let count = isize::try_from(text.len()).ok()?;
    // SAFETY: `count` units, which the string copies.
    Owned::new(unsafe { CFStringCreateWithCharacters(ptr::null(), text.as_ptr(), count) })
}

/// A text of these UTF-16 units with the same attributes all over.
pub(super) fn attributed(text: &[u16], attributes: &Owned) -> Option<Owned> {
    let string = string(text)?;
    // SAFETY: a string and a dictionary, both of which it copies or keeps.
    Owned::new(unsafe {
        CFAttributedStringCreate(ptr::null(), string.as_ptr(), attributes.as_ptr())
    })
}
