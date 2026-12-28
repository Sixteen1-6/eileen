//! Core Foundation, whose objects the system answers with: one reference to an object, and what
//! texts, numbers, flags, arrays and dictionaries hold.

use std::ffi::c_void;
use std::marker::PhantomData;
use std::ptr::{self, NonNull};

/// A `CFTypeRef`, or a pointer to an object of one of its kinds.
pub(super) type Ref = *const c_void;

/// `CFRange`.
#[repr(C)]
pub(super) struct Range {
    pub(super) start: isize,
    pub(super) length: isize,
}

// CoreFoundation/CFBase.h, CFString.h, CFNumber.h, CFArray.h and CFDictionary.h.
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRetain(object: Ref) -> Ref;
    fn CFRelease(object: Ref);
    fn CFGetTypeID(object: Ref) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFStringGetLength(text: Ref) -> isize;
    fn CFStringGetCharacters(text: Ref, range: Range, units: *mut u16);
    fn CFStringCreateWithCharacters(allocator: Ref, units: *const u16, count: isize) -> Ref;
    fn CFNumberGetTypeID() -> usize;
    fn CFNumberGetValue(number: Ref, kind: isize, value: *mut c_void) -> u8;
    fn CFNumberCreate(allocator: Ref, kind: isize, value: *const c_void) -> Ref;
    fn CFBooleanGetTypeID() -> usize;
    fn CFBooleanGetValue(flag: Ref) -> u8;
    fn CFArrayGetTypeID() -> usize;
    fn CFArrayCreate(allocator: Ref, values: *const Ref, count: isize, calls: *const c_void)
    -> Ref;
    fn CFArrayGetCount(array: Ref) -> isize;
    fn CFArrayGetValueAtIndex(array: Ref, index: isize) -> Ref;
    fn CFDictionaryGetTypeID() -> usize;
    fn CFDictionaryCreate(
        allocator: Ref,
        keys: *const Ref,
        values: *const Ref,
        count: isize,
        key_calls: *const c_void,
        value_calls: *const c_void,
    ) -> Ref;
    fn CFDictionaryGetValue(dictionary: Ref, key: Ref) -> Ref;

    /// A `CFArrayCallBacks`, for an array that keeps its objects.
    static kCFTypeArrayCallBacks: c_void;
    /// The same for the names and for the objects of a dictionary.
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    static kCFBooleanTrue: NonNull<c_void>;
    static kCFBooleanFalse: NonNull<c_void>;
}

/// `kCFNumberSInt64Type`.
const INTEGER: isize = 4;
/// `kCFNumberDoubleType`.
const DOUBLE: isize = 13;

/// One reference to an object, given back when this goes.
#[derive(Debug, PartialEq)]
pub(super) struct Owned(NonNull<c_void>);

// SAFETY: any thread may hold an object of Core Foundation's and give it back, and none of them changes
// here but for an element of Accessibility's, which has the time that its next question may take. Two
// calls can ask the same one at once. The headers do not say whether they may. An engineer of Apple's
// accessibility wrote that it is no trouble:
// https://lists.apple.com/archives/accessibility-dev/2012/Dec/msg00025.html
unsafe impl Send for Owned {}

impl Owned {
    /// Takes over the reference that a `Create` or a `Copy` function gave, or `None` for null.
    pub(super) const fn new(object: Ref) -> Option<Self> {
        match NonNull::new(object.cast_mut()) {
            Some(object) => Some(Self(object)),
            None => None,
        }
    }

    /// The object, to look at while this holds it.
    pub(super) const fn value(&self) -> Value<'_> {
        Value(self.0, PhantomData)
    }
}

impl Clone for Owned {
    fn clone(&self) -> Self {
        // SAFETY: an object, which gets one reference more. It answers the object itself.
        let _same = unsafe { CFRetain(self.0.as_ptr()) };
        Self(self.0)
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the reference that this holds, given back once.
        unsafe { CFRelease(self.0.as_ptr()) };
    }
}

/// An object, or one inside it, for as long as something holds the first. It may be of any kind: a
/// question that is not for its kind has no answer.
#[derive(Clone, Copy)]
pub(super) struct Value<'a>(NonNull<c_void>, PhantomData<&'a ()>);

impl<'a> Value<'a> {
    /// An object that `_holder` keeps, or `None` for null.
    ///
    /// # Safety
    ///
    /// `object` is an object of Core Foundation's or of a class that stands for one, such as
    /// `NSString`, or null, and lives at least as long as `_holder`.
    pub(super) const unsafe fn kept_by<T>(object: Ref, _holder: &'a T) -> Option<Self> {
        match NonNull::new(object.cast_mut()) {
            Some(object) => Some(Self(object, PhantomData)),
            None => None,
        }
    }

    pub(super) const fn as_ptr(self) -> Ref {
        self.0.as_ptr()
    }

    /// The object for longer than what holds it now.
    pub(super) fn keep(self) -> Option<Owned> {
        // SAFETY: an object, which gets one reference more.
        Owned::new(unsafe { CFRetain(self.as_ptr()) })
    }

    /// The text, or as much of a long one as anybody here reads.
    pub(super) fn text(self) -> Option<String> {
        self.start(1 << 16)
    }

    /// The text up to `most` UTF-16 units of it.
    pub(super) fn start(self, most: isize) -> Option<String> {
        // SAFETY: it takes nothing.
        if self.kind() != unsafe { CFStringGetTypeID() } {
            return None;
        }
        // SAFETY: a string.
        let length = unsafe { CFStringGetLength(self.as_ptr()) }.min(most);
        let mut units = vec![0; usize::try_from(length).ok()?];
        let range = Range { start: 0, length };
        // SAFETY: a string, a range inside it, and room for as many units.
        unsafe { CFStringGetCharacters(self.as_ptr(), range, units.as_mut_ptr()) };
        Some(String::from_utf16_lossy(&units))
    }

    pub(super) fn integer(self) -> Option<i64> {
        let mut integer = 0_i64;
        // SAFETY: room for an integer, which this type is.
        unsafe { self.read(INTEGER, (&raw mut integer).cast()) }.then_some(integer)
    }

    pub(super) fn number(self) -> Option<f64> {
        let mut number = 0.0_f64;
        // SAFETY: room for a number, which this type is.
        unsafe { self.read(DOUBLE, (&raw mut number).cast()) }.then_some(number)
    }

    pub(super) fn flag(self) -> Option<bool> {
        // SAFETY: it takes nothing.
        let is_flag = self.kind() == unsafe { CFBooleanGetTypeID() };
        // SAFETY: a flag.
        is_flag.then(|| unsafe { CFBooleanGetValue(self.as_ptr()) } != 0)
    }

    /// Writes the number, if it is one that this type can hold, and answers whether it did.
    ///
    /// # Safety
    ///
    /// `room` can be written to and has room for a number of the type that `kind` names.
    unsafe fn read(self, kind: isize, room: *mut c_void) -> bool {
        // SAFETY: it takes nothing.
        let is_number = self.kind() == unsafe { CFNumberGetTypeID() };
        // SAFETY: a number, and the caller's room.
        is_number && unsafe { CFNumberGetValue(self.as_ptr(), kind, room) } != 0
    }

    /// What the array holds, in order. What is no array holds nothing.
    pub(super) fn items(self) -> impl Iterator<Item = Self> {
        self.list().into_iter().flatten()
    }

    /// What the array holds, in order, or `None` for what is no array.
    pub(super) fn list(self) -> Option<impl Iterator<Item = Self>> {
        // SAFETY: it takes nothing.
        if self.kind() != unsafe { CFArrayGetTypeID() } {
            return None;
        }
        // SAFETY: an array.
        let count = unsafe { CFArrayGetCount(self.as_ptr()) };
        Some((0..count).filter_map(move |nth| {
            // SAFETY: the array, which holds more than `nth` objects and does not change.
            self.inside(unsafe { CFArrayGetValueAtIndex(self.as_ptr(), nth) })
        }))
    }

    /// What the dictionary has under this name.
    pub(super) fn get(self, name: &str) -> Option<Self> {
        let name = string(name)?;
        // SAFETY: it takes nothing.
        if self.kind() != unsafe { CFDictionaryGetTypeID() } {
            return None;
        }
        // SAFETY: a dictionary, whose keys and values are objects, and a string.
        self.inside(unsafe { CFDictionaryGetValue(self.as_ptr(), name.value().as_ptr()) })
    }

    /// The number of the kind of object that it is, as `CFStringGetTypeID` gives it for a text.
    pub(super) fn kind(self) -> usize {
        // SAFETY: an object.
        unsafe { CFGetTypeID(self.as_ptr()) }
    }

    /// An object that this one holds, or `None` for null.
    const fn inside(self, object: Ref) -> Option<Self> {
        match NonNull::new(object.cast_mut()) {
            Some(object) => Some(Self(object, self.1)),
            None => None,
        }
    }
}

/// A flag, which lives as long as the process.
pub(super) fn flag(is_set: bool) -> Value<'static> {
    let flag = if is_set {
        // SAFETY: a constant that the framework sets as it loads.
        unsafe { kCFBooleanTrue }
    } else {
        // SAFETY: as above.
        unsafe { kCFBooleanFalse }
    };
    Value(flag, PhantomData)
}

pub(super) fn string(text: &str) -> Option<Owned> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let count = isize::try_from(units.len()).ok()?;
    // SAFETY: `count` units, which the string copies.
    Owned::new(unsafe { CFStringCreateWithCharacters(ptr::null(), units.as_ptr(), count) })
}

/// A whole number, such as the one of a window.
pub(super) fn number(number: f64) -> Option<Owned> {
    let value = (&raw const number).cast();
    // SAFETY: a number of the type that this names, which the object copies.
    Owned::new(unsafe { CFNumberCreate(ptr::null(), DOUBLE, value) })
}

pub(super) fn integer(number: i64) -> Option<Owned> {
    let value = (&raw const number).cast();
    // SAFETY: a number of the type that this names, which the object copies.
    Owned::new(unsafe { CFNumberCreate(ptr::null(), INTEGER, value) })
}

/// A dictionary with these objects under these names, or `None` when one of them is none.
pub(super) fn dictionary(entries: &[(&str, Option<Owned>)]) -> Option<Owned> {
    let names = entries.iter().map(|(name, _)| string(name)).collect::<Option<Vec<_>>>()?;
    let objects = entries.iter().map(|(_, object)| object.as_ref()).collect::<Option<Vec<_>>>()?;
    let keys: Vec<Ref> = names.iter().map(|name| name.value().as_ptr()).collect();
    let values: Vec<Ref> = objects.iter().map(|object| object.value().as_ptr()).collect();
    let count = isize::try_from(entries.len()).ok()?;
    let (keeps_keys, keeps_values) =
        (&raw const kCFTypeDictionaryKeyCallBacks, &raw const kCFTypeDictionaryValueCallBacks);
    let (keys, values) = (keys.as_ptr(), values.as_ptr());
    // SAFETY: `count` names and as many objects, each of which the dictionary keeps by the calls that are
    // made for that.
    Owned::new(unsafe {
        CFDictionaryCreate(ptr::null(), keys, values, count, keeps_keys, keeps_values)
    })
}

/// An array of these texts.
pub(super) fn strings(texts: &[&str]) -> Option<Owned> {
    array(&texts.iter().map(|text| string(text)).collect::<Option<Vec<_>>>()?)
}

pub(super) fn array(objects: &[Owned]) -> Option<Owned> {
    let values: Vec<Ref> = objects.iter().map(|object| object.value().as_ptr()).collect();
    let count = isize::try_from(values.len()).ok()?;
    let calls = &raw const kCFTypeArrayCallBacks;
    // SAFETY: `count` objects, each of which the array keeps by the calls that are made for that.
    Owned::new(unsafe { CFArrayCreate(ptr::null(), values.as_ptr(), count, calls) })
}

#[cfg(test)]
mod tests {
    use super::{Owned, Value, array, dictionary, flag, integer, number, string, strings};

    fn text_of(text: &str) -> Owned {
        string(text).unwrap()
    }

    #[test]
    fn a_text_comes_back_as_it_was() {
        for text in ["", "TextEdit", "Kalender für März", "日本語 and 👩‍🚀"] {
            assert_eq!(text_of(text).value().text().as_deref(), Some(text));
        }
        let long = text_of(&"x".repeat(70_000));
        assert_eq!(long.value().text().map(|text| text.len()), Some(65_536));
        assert_eq!(long.value().start(3).as_deref(), Some("xxx"));
        assert_eq!(text_of("ok").value().start(3).as_deref(), Some("ok"));
    }

    /// The system can answer with something of another kind than its documents say.
    #[test]
    fn a_question_that_is_not_for_an_object_s_kind_has_no_answer() {
        let text = text_of("12");
        let text = text.value();
        assert_eq!((text.integer(), text.number()), (None, None));
        assert!(text.get("X").is_none() && text.items().next().is_none());
        assert!(text.flag().is_none());
    }

    #[test]
    fn an_array_keeps_its_texts_and_a_text_outlives_it() {
        let array = strings(&["AXTitle", "AXWindows"]).unwrap();
        let texts: Vec<_> = array.value().items().filter_map(Value::text).collect();
        assert_eq!(texts, ["AXTitle", "AXWindows"]);
        let kept = array.value().items().next().and_then(Value::keep).unwrap();
        drop(array);
        assert_eq!(kept.value().text().as_deref(), Some("AXTitle"));
    }

    #[test]
    fn a_number_comes_back_as_it_was() {
        let half = number(-0.5).unwrap();
        assert_eq!((half.value().number(), half.value().text()), (Some(-0.5), None));
        assert_eq!(number(30.0).unwrap().value().integer(), Some(30));
        let whole = array(&[integer(-7).unwrap(), integer(1 << 40).unwrap()]).unwrap();
        let whole: Vec<_> = whole.value().items().filter_map(Value::integer).collect();
        assert_eq!(whole, [-7, 1 << 40]);
    }

    #[test]
    fn a_dictionary_keeps_what_it_has_under_each_name() {
        let entries = [("AXSearchKey", string("fields")), ("AXResultsLimit", integer(256))];
        let whole = dictionary(&entries).unwrap();
        drop(entries);
        let whole = whole.value();
        assert_eq!(whole.get("AXSearchKey").and_then(Value::text).as_deref(), Some("fields"));
        assert_eq!(whole.get("AXResultsLimit").and_then(Value::integer), Some(256));
        assert!(whole.get("AXDirection").is_none());
        assert!(dictionary(&[("AXSearchKey", None)]).is_none());
    }

    #[test]
    fn a_flag_is_what_it_says() {
        assert_eq!([flag(true).flag(), flag(false).flag()], [Some(true), Some(false)]);
    }
}
