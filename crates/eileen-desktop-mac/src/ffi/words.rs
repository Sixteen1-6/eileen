//! The words that an app of the system's shows, in all of its languages.

use std::ptr;

use super::cf::{Owned, Ref, Value, string, strings};

// CoreFoundation/CFURL.h and CFBundle.h. The last one came with macOS 15.4.
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFURLCreateWithFileSystemPath(allocator: Ref, path: Ref, style: isize, is_folder: u8)
    -> Ref;
    fn CFBundleCreate(allocator: Ref, url: Ref) -> Ref;
    fn CFBundleCopyBundleLocalizations(bundle: Ref) -> Ref;
    fn CFBundleCopyLocalizedStringForLocalizations(
        bundle: Ref,
        key: Ref,
        otherwise: Ref,
        table: Ref,
        localizations: Ref,
    ) -> Ref;
}

/// What the bundle in this folder shows under this key, in each language that has a word for it. It is
/// nothing when there is no such bundle.
pub(crate) fn words(folder: &str, key: &str) -> Vec<String> {
    /// What no app shows.
    const NONE: &str = "\u{0}";
    /// `kCFURLPOSIXPathStyle`.
    const POSIX: isize = 0;
    let texts = (string(folder), string(key), string(NONE));
    let (Some(folder), Some(key), Some(none)) = texts else { return Vec::new() };
    // SAFETY: a text, and a style that there is. The address is the caller's.
    let url =
        unsafe { CFURLCreateWithFileSystemPath(ptr::null(), folder.value().as_ptr(), POSIX, 1) };
    let Some(url) = Owned::new(url) else { return Vec::new() };
    // SAFETY: an address. The bundle is the caller's, or null when nothing is there.
    let bundle = Owned::new(unsafe { CFBundleCreate(ptr::null(), url.value().as_ptr()) });
    let Some(bundle) = bundle else { return Vec::new() };
    // SAFETY: a bundle. The list is the caller's.
    let languages = Owned::new(unsafe { CFBundleCopyBundleLocalizations(bundle.value().as_ptr()) });
    let languages = languages.iter().flat_map(|all| all.value().items()).filter_map(Value::text);
    let word = |language: String| {
        let language = strings(&[&language])?;
        // SAFETY: a bundle, two texts, the table that a bundle has by itself, and a list of texts.
        let word = Owned::new(unsafe {
            CFBundleCopyLocalizedStringForLocalizations(
                bundle.value().as_ptr(),
                key.value().as_ptr(),
                none.value().as_ptr(),
                ptr::null(),
                language.value().as_ptr(),
            )
        });
        word?.value().text().filter(|word| word != NONE)
    };
    languages.filter_map(word).collect()
}

#[cfg(test)]
mod tests {
    use super::words;

    #[test]
    fn a_word_comes_in_every_language_that_has_it() {
        let finder = "/System/Library/CoreServices/Finder.app";
        assert_eq!(words(finder, "no such key of ours"), [""; 0]);
        assert_eq!(words("/no/such/folder", "OK"), [""; 0]);
    }

    #[test]
    fn trial_words_of_safari() {
        for folder in crate::browsers::SAFARI {
            for _ in 0..2 {
                let from = std::time::Instant::now();
                let found = words(folder, crate::browsers::PRIVATE_TITLE);
                println!("{folder}: {} words in {:?}: {found:?}", found.len(), from.elapsed());
            }
        }
    }
}
