//! Core Foundation, whose objects Core Graphics and Core Text make and take: one reference to an
//! object, and a text with the attributes it is laid out with.

use std::ffi::c_void;
use std::ptr::{self, NonNull};

/// A `CFTypeRef`, or a pointer to an object of one of its kinds.
pub(super) type Ref = *const c_void;

/// A dictionary's callbacks, of which this crate needs only the addresses.
type Callbacks = [usize; 5];

// CoreFoundation/CFBase.h, CFString.h, CFDictionary.h and CFAttributedString.h.
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeDictionaryKeyCallBacks: Callbacks;
    static kCFTypeDictionaryValueCallBacks: Callbacks;
    fn CFRelease(object: Ref);
    fn CFStringCreateWithCharacters(allocator: Ref, characters: *const u16, count: isize) -> Ref;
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
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the reference that this holds, given back once.
        unsafe { CFRelease(self.as_ptr()) };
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

/// A text of these UTF-16 units with the same attributes all over.
pub(super) fn attributed(text: &[u16], attributes: &Owned) -> Option<Owned> {
    let count = isize::try_from(text.len()).ok()?;
    // SAFETY: `count` units, which the string copies.
    let string = unsafe { CFStringCreateWithCharacters(ptr::null(), text.as_ptr(), count) };
    let string = Owned::new(string)?;
    // SAFETY: a string and a dictionary, both of which it copies or keeps.
    Owned::new(unsafe {
        CFAttributedStringCreate(ptr::null(), string.as_ptr(), attributes.as_ptr())
    })
}
