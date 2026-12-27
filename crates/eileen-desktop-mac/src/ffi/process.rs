//! A running process: the program that it runs, and the app that it is.

use std::ffi::c_void;

use super::cf::Value;
use super::objc::{Object, Pool, class, messages, method};

messages! {
    GIVES: fn() -> Object;
    GIVES_NUMBER: fn() -> isize;
    OF_PROCESS: fn(i32) -> Object;
}

// libproc.h, in libSystem, which every process links.
unsafe extern "C" {
    fn proc_pidpath(pid: i32, path: *mut c_void, size: u32) -> i32;
}

/// The path of the program that a process runs, or `None` when there is no such process. The kernel
/// knows it, so this looks at no file.
pub(crate) fn program(pid: u32) -> Option<String> {
    /// `PROC_PIDPATHINFO_MAXSIZE`.
    const ROOM: u32 = 4 * 1024;
    let mut path = vec![0_u8; usize::try_from(ROOM).ok()?];
    // SAFETY: room for as many bytes as it says.
    let length = unsafe { proc_pidpath(i32::try_from(pid).ok()?, path.as_mut_ptr().cast(), ROOM) };
    path.truncate(usize::try_from(length).ok()?);
    (!path.is_empty()).then(|| String::from_utf8_lossy(&path).into_owned())
}

/// The bundle identifier of the app that a process is, or `None` when it is none.
///
/// Launch Services knows it. To read it from the app's own files would make macOS ask the user for
/// their Downloads or Desktop folder when the app is in one of them.
pub(crate) fn bundle_id(pid: u32) -> Option<String> {
    let pool = Pool::new();
    let app = app(pid, &pool)?;
    // SAFETY: an `NSRunningApplication`.
    let name = unsafe { GIVES(app, method(c"bundleIdentifier")) };
    // SAFETY: an `NSString` that the app or the pool has, or nil.
    unsafe { Value::kept_by(name, &pool) }?.text()
}

/// The folder of the app that a process is, or `None` when it is none. Launch Services knows this one
/// too.
pub(crate) fn folder(pid: u32) -> Option<String> {
    let pool = Pool::new();
    let app = app(pid, &pool)?;
    // SAFETY: an `NSRunningApplication`.
    let address = unsafe { GIVES(app, method(c"bundleURL")) };
    if address.is_null() {
        return None;
    }
    // SAFETY: an `NSURL`, which the pool or the app has.
    let path = unsafe { GIVES(address, method(c"path")) };
    // SAFETY: an `NSString` that the address or the pool has, or nil.
    unsafe { Value::kept_by(path, &pool) }?.text()
}

/// Whether a process is an app with a place in the Dock, as every one is whose windows a user can
/// minimize or hide.
pub(crate) fn is_regular(pid: u32) -> bool {
    /// `NSApplicationActivationPolicyRegular`.
    const REGULAR: isize = 0;
    let pool = Pool::new();
    // SAFETY: an `NSRunningApplication`.
    let policy = |app| unsafe { GIVES_NUMBER(app, method(c"activationPolicy")) };
    app(pid, &pool).map(policy) == Some(REGULAR)
}

/// The `NSRunningApplication` of a process, which the pool has.
fn app(pid: u32, _pool: &Pool) -> Option<Object> {
    let (class, pid) = (class(c"NSRunningApplication")?, i32::try_from(pid).ok()?);
    let find = method(c"runningApplicationWithProcessIdentifier:");
    // SAFETY: `NSRunningApplication` has this method, which any thread may call.
    let app = unsafe { OF_PROCESS(class, find, pid) };
    (!app.is_null()).then_some(app)
}

#[cfg(test)]
mod tests {
    use super::{bundle_id, folder, is_regular, program};

    #[test]
    fn a_process_has_its_program_and_only_an_app_a_bundle_identifier() {
        let this = std::process::id();
        let path = std::env::current_exe().unwrap().canonicalize().unwrap();
        assert_eq!(program(this).as_deref(), path.to_str());
        assert_eq!((bundle_id(this), folder(this)), (None, None));
        // The first process belongs to another user, as those that ask for a password do.
        assert_eq!(program(1).as_deref(), Some("/sbin/launchd"));
        for nobody in [u32::MAX, 99_999_999] {
            assert_eq!([program(nobody), bundle_id(nobody), folder(nobody)], [None, None, None]);
            assert!(!is_regular(nobody));
        }
    }
}
