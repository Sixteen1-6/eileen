//! What an app says of itself in its bundle, as far as anybody here asks.

use std::ptr;

use super::cf::{Owned, Ref, Value, string};

// CoreFoundation/CFURL.h and CFBundle.h.
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFURLCreateWithFileSystemPath(allocator: Ref, path: Ref, style: isize, is_folder: u8)
    -> Ref;
    fn CFBundleCopyInfoDictionaryForURL(url: Ref) -> Ref;
}

/// The address of a folder.
pub(super) fn address(folder: &str) -> Option<Owned> {
    /// `kCFURLPOSIXPathStyle`.
    const POSIX: isize = 0;
    let folder = string(folder)?;
    // SAFETY: a text, and a style that there is. The address is the caller's.
    Owned::new(unsafe {
        CFURLCreateWithFileSystemPath(ptr::null(), folder.value().as_ptr(), POSIX, 1)
    })
}

/// Whether the app in this folder says that it edits documents, or `None` when no app is there that says
/// anything.
pub(crate) fn edits_documents(folder: &str) -> Option<bool> {
    let url = address(folder)?;
    // SAFETY: an address. The dictionary is the caller's, or null when there is none.
    let says = Owned::new(unsafe { CFBundleCopyInfoDictionaryForURL(url.value().as_ptr()) })?;
    let edits = |kind: Value<'_>| {
        let role = kind.get("CFBundleTypeRole").and_then(Value::text);
        role.as_deref() == Some("Editor") || kind.get("NSDocumentClass").is_some()
    };
    let program = says.value().get("CFBundleExecutable");
    let kinds = says.value().get("CFBundleDocumentTypes");
    program.map(|_| kinds.is_some_and(|kinds| kinds.items().any(edits)))
}

#[cfg(test)]
mod tests {
    use super::edits_documents;

    #[test]
    fn an_app_says_whether_it_edits_documents() {
        assert_eq!(edits_documents("/System/Applications/TextEdit.app"), Some(true));
        assert_eq!(edits_documents("/System/Applications/Calculator.app"), Some(false));
        let name = format!("eileen-says-{}.app", std::process::id());
        let bundle = std::env::temp_dir().join(name);
        std::fs::create_dir_all(bundle.join("Contents")).unwrap();
        let folder = bundle.to_str().unwrap();
        assert_eq!(edits_documents(folder), None);
        let says = |kinds: &str| {
            let program = "<key>CFBundleExecutable</key><string>program</string>";
            let all = format!("<plist version=\"1.0\"><dict>{program}{kinds}</dict></plist>");
            std::fs::write(bundle.join("Contents/Info.plist"), all).unwrap();
            edits_documents(folder)
        };
        let kinds =
            |kinds: &str| says(&format!("<key>CFBundleDocumentTypes</key><array>{kinds}</array>"));
        let shows = "<dict><key>CFBundleTypeRole</key><string>Viewer</string></dict>";
        let edits = "<dict><key>CFBundleTypeRole</key><string>Editor</string></dict>";
        let has = "<dict><key>NSDocumentClass</key><string>Letter</string></dict>";
        assert_eq!([says(""), kinds(""), kinds(shows)], [Some(false); 3]);
        assert_eq!([kinds(&format!("{shows}{edits}")), kinds(has)], [Some(true); 2]);
        std::fs::remove_dir_all(&bundle).unwrap();
        assert_eq!(edits_documents("/no/such/app"), None);
    }
}
