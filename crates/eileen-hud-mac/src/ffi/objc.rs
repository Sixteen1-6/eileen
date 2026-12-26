//! The Objective-C runtime: a class, a method's name, a message to an object, a reference to one, and
//! the pool that the system leaves its own in.

use std::ffi::{CStr, c_char, c_void};
use std::ptr::NonNull;

/// An `id`, or a pointer to an object of one class.
pub(super) type Object = *mut c_void;
/// A `SEL`.
pub(super) type Selector = *mut c_void;

// `AppKit`'s classes are found by name.
#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

// objc/runtime.h and objc/message.h. The runtime also exports what `@autoreleasepool` and a
// reference under ARC compile to.
#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Object;
    fn sel_registerName(name: *const c_char) -> Selector;
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
    fn objc_retain(object: Object) -> Object;
    fn objc_release(object: Object);
    pub(super) fn objc_msgSend();
}

/// `objc_msgSend` once for each type of method that is called through it, whose object and selector
/// come first. Every call says why its object has the method it names.
macro_rules! messages {
    ($($name:ident: fn($($takes:ty),*) $(-> $gives:ty)?;)*) => {$(
        const $name: unsafe extern "C" fn(
            $crate::ffi::objc::Object, $crate::ffi::objc::Selector $(, $takes)*
        ) $(-> $gives)? = {
            type Method = unsafe extern "C" fn(
                $crate::ffi::objc::Object, $crate::ffi::objc::Selector $(, $takes)*
            ) $(-> $gives)?;
            // SAFETY: a function pointer either way.
            unsafe {
                std::mem::transmute::<unsafe extern "C" fn(), Method>(
                    $crate::ffi::objc::objc_msgSend,
                )
            }
        };
    )*};
}
pub(super) use messages;

/// The class of this name, one of `AppKit`'s or of the frameworks that it brings with it.
pub(super) fn class(name: &CStr) -> Option<Object> {
    // SAFETY: a C string.
    let class = unsafe { objc_getClass(name.as_ptr()) };
    (!class.is_null()).then_some(class)
}

pub(super) fn method(name: &CStr) -> Selector {
    // SAFETY: a C string, which the runtime copies.
    unsafe { sel_registerName(name.as_ptr()) }
}

/// One reference to an object, given back when this goes.
pub(super) struct Held(NonNull<c_void>);

impl Held {
    /// Takes over the reference that `alloc` and `init` gave, or `None` for nil.
    pub(super) const fn new(object: Object) -> Option<Self> {
        match NonNull::new(object) {
            Some(object) => Some(Self(object)),
            None => None,
        }
    }

    /// Takes a reference to an object that a pool has, or `None` for nil.
    ///
    /// # Safety
    ///
    /// `object` is an object that lives, or nil.
    pub(super) unsafe fn keep(object: Object) -> Option<Self> {
        // SAFETY: the caller's, and nil gives nil.
        Self::new(unsafe { objc_retain(object) })
    }

    pub(super) const fn as_ptr(&self) -> Object {
        self.0.as_ptr()
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        // An object can leave others behind as it goes.
        let _pool = Pool::new();
        // SAFETY: the reference that this holds, given back once.
        unsafe { objc_release(self.as_ptr()) };
    }
}

/// An autorelease pool. Dropping it frees what the calls made in its time left in it. Each entry of
/// the surface and of its texts has one, since this process has no loop of `AppKit`'s, which would
/// empty its own.
pub(crate) struct Pool(*mut c_void);

impl Pool {
    pub(crate) fn new() -> Self {
        // SAFETY: popped once, on this thread, since a pointer keeps it from being sent.
        Self(unsafe { objc_autoreleasePoolPush() })
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        // SAFETY: the pool that `new` pushed, after every pool made later went.
        unsafe { objc_autoreleasePoolPop(self.0) };
    }
}
