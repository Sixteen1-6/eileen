//! What Launch Services knows of the apps on this Mac: which of them open web pages.

use std::ffi::c_void;
use std::mem;

use eileen_platform::PlatformError;

use super::cf::{Owned, Ref, Value, string};
use super::found;

/// The bundle identifiers of the apps that open web addresses and the files of web pages too, as every
/// app does that the user can choose as their browser.
///
/// Apple has had both functions deprecated since macOS 12. What came instead gives the places of the
/// apps, and to read there what they are would make macOS ask the user for their Downloads folder when
/// one of them is in it. So these are looked up, and a macOS without them gives an error.
pub(crate) fn openers() -> Result<Vec<String>, PlatformError> {
    type OfAddress = unsafe extern "C" fn(Ref) -> Ref;
    type OfFile = unsafe extern "C" fn(Ref, u32) -> Ref;
    /// `kLSRolesViewer`: to show them, not only to edit them.
    const SHOWS: u32 = 1 << 1;
    let addresses = found(c"LSCopyAllHandlersForURLScheme");
    // SAFETY: null, or this function of LaunchServices/LSInfo.h, whose type this is.
    let of_address = unsafe { mem::transmute::<*mut c_void, Option<OfAddress>>(addresses) };
    let files = found(c"LSCopyAllRoleHandlersForContentType");
    // SAFETY: as above.
    let of_file = unsafe { mem::transmute::<*mut c_void, Option<OfFile>>(files) };
    let apps = || {
        let (scheme, kind) = (string("https")?, string("public.html")?);
        // SAFETY: a text that lives until this is over. The list is the caller's.
        let addresses = Owned::new(unsafe { of_address?(scheme.value().as_ptr()) })?;
        // SAFETY: as above, and a flag of the header's.
        let files = Owned::new(unsafe { of_file?(kind.value().as_ptr(), SHOWS) })?;
        let files: Vec<_> = files.value().items().filter_map(Value::text).collect();
        let both = addresses.value().items().filter_map(Value::text);
        Some(both.filter(|app| files.contains(app)).collect())
    };
    // Safari is on every Mac, so there is always one.
    apps().ok_or(PlatformError::Unavailable { what: "which apps are browsers" })
}

#[cfg(test)]
mod tests {
    use super::openers;

    #[test]
    fn a_browser_opens_web_pages_and_an_editor_only_their_files() {
        let openers = openers().unwrap();
        let opens = |id: &str| openers.iter().any(|opener| opener == id);
        assert!(opens("com.apple.Safari"), "{openers:?}");
        assert!(!opens("com.apple.TextEdit"), "{openers:?}");
    }
}
