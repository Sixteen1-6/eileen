//! What an app says of itself in its bundle, as far as anybody here asks.

use std::ptr;

use super::cf::{Owned, Ref, Value, string};
use super::words::names;
use crate::bundles::Bundle;

// CoreFoundation/CFURL.h and CFBundle.h.
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFURLCreateWithFileSystemPath(allocator: Ref, path: Ref, style: isize, is_folder: u8)
    -> Ref;
    fn CFURLCopyResourcePropertyForKey(url: Ref, key: Ref, value: *mut Ref, error: *mut Ref) -> u8;
    fn CFBundleCopyInfoDictionaryForURL(url: Ref) -> Ref;

    static kCFURLLocalizedNameKey: Ref;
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

/// What the app at this address says of itself, or `None` when no app is there that can start.
fn says(url: &Owned) -> Option<Owned> {
    // SAFETY: an address. The dictionary is the caller's, or null when there is none.
    let says = Owned::new(unsafe { CFBundleCopyInfoDictionaryForURL(url.value().as_ptr()) })?;
    let can_start = says.value().get("CFBundleExecutable").is_some();
    can_start.then_some(says)
}

/// The name that the system shows for what is at this address. It is in the user's language if this program
/// has that too.
fn shown(url: &Owned) -> Option<String> {
    // SAFETY: a constant that the framework sets as it loads.
    let key = unsafe { kCFURLLocalizedNameKey };
    let mut name = ptr::null();
    // SAFETY: an address, the name of what is asked for, room for the answer, which is the caller's, and
    // none for an error.
    let has_one = unsafe {
        CFURLCopyResourcePropertyForKey(url.value().as_ptr(), key, &raw mut name, ptr::null_mut())
    };
    Owned::new(name).filter(|_| has_one != 0)?.value().text()
}

/// What the app in this folder says of itself, or `None` when none is there that can start.
pub(crate) fn bundle(folder: &str) -> Option<Bundle> {
    let url = address(folder)?;
    let says = says(&url)?;
    let get = |key| says.value().get(key);
    let own = ["CFBundleDisplayName", "CFBundleName", "CFBundleSpokenName"].into_iter();
    let others = get("CFBundleAlternateNames").into_iter().flat_map(Value::items);
    let said = own.filter_map(get).chain(others).filter_map(Value::text);
    Some(Bundle {
        path: folder.to_owned(),
        id: get("CFBundleIdentifier").and_then(Value::text).filter(|id| !id.is_empty()),
        names: shown(&url).into_iter().chain(names(&url)).chain(said).collect(),
        version: get("CFBundleShortVersionString").and_then(Value::text),
        is_background: get("LSBackgroundOnly").is_some_and(is_set),
    })
}

/// Whether a mark is set, which can be written as a flag, as a number and as a text.
fn is_set(mark: Value<'_>) -> bool {
    let is_a_yes = |text: String| ["1", "yes", "true"].contains(&text.to_lowercase().as_str());
    let flag = mark.flag().or_else(|| mark.integer().map(|number| number != 0));
    flag.or_else(|| mark.text().map(is_a_yes)).unwrap_or_default()
}

/// Whether the app in this folder says that it edits documents, or `None` when no app is there that says
/// anything.
pub(crate) fn edits_documents(folder: &str) -> Option<bool> {
    let says = says(&address(folder)?)?;
    let edits = |kind: Value<'_>| {
        let role = kind.get("CFBundleTypeRole").and_then(Value::text);
        role.as_deref() == Some("Editor") || kind.get("NSDocumentClass").is_some()
    };
    let kinds = says.value().get("CFBundleDocumentTypes");
    Some(kinds.is_some_and(|kinds| kinds.items().any(edits)))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{Value, bundle, edits_documents};
    use crate::bundles::Bundle;
    use crate::ffi::words::spoken;

    /// An app of a test's own, which goes with it.
    struct Made(PathBuf);

    impl Made {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("eileen-{name}-{}", std::process::id()));
            std::fs::create_dir_all(folder.join("Made.app/Contents")).unwrap();
            Self(folder)
        }

        fn folder(&self) -> String {
            self.0.join("Made.app").to_str().unwrap().to_owned()
        }

        /// Has it say this of itself, with the name of its program.
        fn says(&self, more: &str) -> String {
            let program = "<key>CFBundleExecutable</key><string>program</string>";
            let all = format!("<plist version=\"1.0\"><dict>{program}{more}</dict></plist>");
            std::fs::write(self.0.join("Made.app/Contents/Info.plist"), all).unwrap();
            self.folder()
        }
    }

    impl Drop for Made {
        fn drop(&mut self) {
            let _gone = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn an_app_says_whether_it_edits_documents() {
        assert_eq!(edits_documents("/System/Applications/TextEdit.app"), Some(true));
        assert_eq!(edits_documents("/System/Applications/Calculator.app"), Some(false));
        let app = Made::new("edits");
        assert_eq!(edits_documents(&app.folder()), None);
        let kinds = |kinds: &str| {
            let kinds = format!("<key>CFBundleDocumentTypes</key><array>{kinds}</array>");
            edits_documents(&app.says(&kinds))
        };
        let shows = "<dict><key>CFBundleTypeRole</key><string>Viewer</string></dict>";
        let edits = "<dict><key>CFBundleTypeRole</key><string>Editor</string></dict>";
        let has = "<dict><key>NSDocumentClass</key><string>Letter</string></dict>";
        assert_eq!([edits_documents(&app.says("")), kinds(""), kinds(shows)], [Some(false); 3]);
        assert_eq!([kinds(&format!("{shows}{edits}")), kinds(has)], [Some(true); 2]);
        assert_eq!(edits_documents("/no/such/app"), None);
    }

    #[test]
    fn an_app_says_what_it_is_and_what_it_is_called() {
        let app = Made::new("says");
        assert_eq!([bundle(&app.folder()), bundle("/no/such/app")], [None, None]);
        let entry = |key: &str, value: &str| format!("<key>{key}</key>{value}");
        let text = |key: &str, value: &str| entry(key, &format!("<string>{value}</string>"));
        let others = "<array><string>Older</string><string>Other</string></array>";
        let all = [
            text("CFBundleIdentifier", "dev.eileen.made"),
            text("CFBundleName", "Own"),
            text("CFBundleDisplayName", "Shown"),
            text("CFBundleSpokenName", "Said"),
            text("CFBundleShortVersionString", "2.10"),
            entry("CFBundleAlternateNames", others),
        ];
        let language = spoken().unwrap().value().items().find_map(Value::text).unwrap();
        let words = app.0.join(format!("Made.app/Contents/Resources/{language}.lproj"));
        std::fs::create_dir_all(&words).unwrap();
        std::fs::write(words.join("InfoPlist.strings"), "CFBundleName = \"Theirs\";").unwrap();
        let folder = app.says(&all.concat());
        let Bundle { path, id, mut names, version, is_background } = bundle(&folder).unwrap();
        assert_eq!((path, is_background), (folder, false));
        assert_eq!(id.as_deref(), Some("dev.eileen.made"));
        assert_eq!(version.as_deref(), Some("2.10"));
        // The user can have the Finder show how a file's name ends.
        assert!(["Made", "Made.app"].contains(&names.remove(0).as_str()));
        assert_eq!(names, ["Theirs", "Shown", "Own", "Said", "Older", "Other"]);
        for (mark, is_background) in [
            ("<true/>", true),
            ("<false/>", false),
            ("<integer>1</integer>", true),
            ("<integer>0</integer>", false),
            ("<string>YES</string>", true),
            ("<string>1</string>", true),
            ("<string>0</string>", false),
        ] {
            let app = bundle(&app.says(&entry("LSBackgroundOnly", mark))).unwrap();
            assert_eq!((app.id, app.is_background), (None, is_background), "{mark}");
        }
    }
}
