//! The Objective-C runtime: a class, a method's name, a message to an object, and the pool that the
//! system leaves its own objects in.

use std::ffi::{CStr, c_char, c_void};

/// An `id`, or a pointer to an object of one class.
pub(super) type Object = *mut c_void;
/// A `SEL`, a method's name in the runtime.
pub(super) type Selector = *mut c_void;

// `AppKit`'s classes are found by name.
#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

// objc/runtime.h and objc/message.h. The runtime also exports what `@autoreleasepool` compiles to.
#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Object;
    fn sel_registerName(name: *const c_char) -> Selector;
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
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
                std::mem::transmute::<unsafe extern "C" fn(), Method>($crate::ffi::objc::objc_msgSend)
            }
        };
    )*};
}
pub(super) use messages;

/// The class of this name, or `None` when no framework that this links has it.
pub(super) fn class(name: &CStr) -> Option<Object> {
    // SAFETY: a C string; linking a framework loaded its classes.
    let class = unsafe { objc_getClass(name.as_ptr()) };
    (!class.is_null()).then_some(class)
}

pub(super) fn method(name: &CStr) -> Selector {
    // SAFETY: a C string, which the runtime copies.
    unsafe { sel_registerName(name.as_ptr()) }
}

/// An autorelease pool, since a thread of Eileen's has none. Dropping it frees what the calls made in
/// its time left in it.
pub(super) struct Pool(*mut c_void);

impl Pool {
    pub(super) fn new() -> Self {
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
