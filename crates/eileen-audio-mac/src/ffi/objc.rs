//! `AVFoundation`'s word on who may use the microphone, through the Objective-C runtime: two class
//! methods of `AVCaptureDevice`, one that reads the state and one that asks the user.

use std::ffi::{CStr, c_char, c_void};
use std::mem;

// objc/runtime.h and objc/message.h. The runtime exports the pool calls that a `@autoreleasepool`
// compiles to.
#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> *mut c_void;
    fn sel_registerName(name: *const c_char) -> *mut c_void;
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
    fn objc_msgSend();
}

// `objc_msgSend` is called through the C type of the method it is to call.
type StatusFor = unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_void) -> isize;
type RequestFor = unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_void, *const Block);

// AVFoundation/AVMediaFormat.h.
#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {
    static AVMediaTypeAudio: *const c_void;
}

// In libSystem, which every process links.
unsafe extern "C" {
    static _NSConcreteGlobalBlock: [*const c_void; 32];
}

/// A block that captures nothing, laid out as clang lays one out (its "Block Implementation
/// Specification").
#[repr(C)]
struct Block {
    class: *const c_void,
    flags: i32,
    reserved: i32,
    invoke: unsafe extern "C" fn(*const Self, u8),
    descriptor: *const Descriptor,
}

#[repr(C)]
struct Descriptor {
    reserved: usize,
    size: usize,
    signature: *const c_char,
}

// SAFETY: both are constants that nothing writes, and the pointers in them are to constants.
unsafe impl Sync for Block {}
// SAFETY: as above.
unsafe impl Sync for Descriptor {}

/// The signature clang gives a `void (^)(BOOL)`.
const TAKES_A_BOOL: &CStr = c"v12@?0B8";

static DESCRIPTOR: Descriptor =
    Descriptor { reserved: 0, size: size_of::<Block>(), signature: TAKES_A_BOOL.as_ptr() };

/// What macOS calls with the user's answer. It does nothing with it: whoever waits for the
/// microphone reads the state again.
static ANSWERED: Block = Block {
    class: (&raw const _NSConcreteGlobalBlock).cast(),
    // `BLOCK_IS_GLOBAL | BLOCK_HAS_SIGNATURE`: it is never copied or freed.
    flags: 1 << 28 | 1 << 30,
    reserved: 0,
    invoke: answered,
    descriptor: &raw const DESCRIPTOR,
};

const unsafe extern "C" fn answered(_: *const Block, _granted: u8) {}

const CLASS: &CStr = c"AVCaptureDevice";

/// `[AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio]`, which never asks the
/// user anything; `None` when there is no such class.
pub(crate) fn microphone_status() -> Option<isize> {
    // SAFETY: a function pointer either way, of the type that `objc_msgSend` has for this method.
    let send = unsafe { mem::transmute::<unsafe extern "C" fn(), StatusFor>(objc_msgSend) };
    with_capture_device(c"authorizationStatusForMediaType:", |class, method, media| {
        // SAFETY: the class has this method, which takes the media type and answers an `NSInteger`.
        unsafe { send(class, method, media) }
    })
}

/// `[AVCaptureDevice requestAccessForMediaType:AVMediaTypeAudio completionHandler:]`, which shows
/// the user a dialog when they were not asked yet, and returns at once.
pub(crate) fn request_microphone() {
    // SAFETY: a function pointer either way, of the type that `objc_msgSend` has for this method.
    let send = unsafe { mem::transmute::<unsafe extern "C" fn(), RequestFor>(objc_msgSend) };
    let method = c"requestAccessForMediaType:completionHandler:";
    let _no_class = with_capture_device(method, |class, method, media| {
        // SAFETY: the class has this method, which takes the media type and a block that lives for
        // ever.
        unsafe { send(class, method, media, &raw const ANSWERED) }
    });
}

/// Runs `call` with the class, the selector `method` names and the audio media type, inside an
/// autorelease pool, since a device thread has none of its own.
fn with_capture_device<T>(
    method: &CStr,
    call: impl FnOnce(*mut c_void, *mut c_void, *const c_void) -> T,
) -> Option<T> {
    // SAFETY: a C string; linking AVFoundation loaded the class.
    let class = unsafe { objc_getClass(CLASS.as_ptr()) };
    if class.is_null() {
        return None;
    }
    // SAFETY: a C string, which the runtime copies.
    let method = unsafe { sel_registerName(method.as_ptr()) };
    // SAFETY: a constant AVFoundation sets as it loads.
    let media = unsafe { AVMediaTypeAudio };
    // SAFETY: popped below, on this thread.
    let pool = unsafe { objc_autoreleasePoolPush() };
    let answer = call(class, method, media);
    // SAFETY: the pool pushed above, the innermost one.
    unsafe { objc_autoreleasePoolPop(pool) };
    Some(answer)
}

#[cfg(test)]
mod tests {
    use std::ffi::{CStr, c_void};
    use std::mem::offset_of;

    use super::{ANSWERED, Block, DESCRIPTOR, Descriptor, TAKES_A_BOOL, microphone_status};

    // dispatch/dispatch.h and Block.h, in libSystem.
    unsafe extern "C" {
        fn dispatch_get_global_queue(class: isize, flags: usize) -> *mut c_void;
        fn dispatch_sync(queue: *mut c_void, block: *const Block);
        fn _Block_copy(block: *const Block) -> *const Block;
        fn _Block_signature(block: *const Block) -> *const std::ffi::c_char;
    }

    /// Asking cannot be tested here without a dialog on someone's screen, so the block it hands
    /// over is given to the system's other users of blocks.
    #[test]
    fn the_answers_block_is_one_the_system_can_copy_describe_and_run() {
        assert_eq!((size_of::<Block>(), offset_of!(Block, invoke)), (32, 16));
        assert_eq!((size_of::<Descriptor>(), DESCRIPTOR.size), (24, 32));
        let block = &raw const ANSWERED;
        // SAFETY: a block that lives for ever.
        assert_eq!(unsafe { _Block_copy(block) }, block, "a global block is its own copy");
        // SAFETY: as above.
        let signature = unsafe { _Block_signature(block) };
        // SAFETY: the block's own C string, which lives for ever.
        assert_eq!(unsafe { CStr::from_ptr(signature) }, TAKES_A_BOOL);
        // SAFETY: class and flags of 0 are the default queue.
        let queue = unsafe { dispatch_get_global_queue(0, 0) };
        // SAFETY: the queue is the system's, and the block reads neither of its arguments.
        unsafe { dispatch_sync(queue, block) };
    }

    #[test]
    fn the_microphones_state_is_read_without_asking() {
        let status = microphone_status().unwrap();
        assert!((0..=3).contains(&status), "AVAuthorizationStatus has no {status}");
    }
}
