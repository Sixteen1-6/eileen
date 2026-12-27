//! The words that an app has for the user, by language.

use std::ptr;

use super::bundle::address;
use super::cf::{Owned, Ref, Value, string, strings};

// CoreFoundation/CFBundle.h and CFLocale.h. The function that takes languages came with macOS 15.4.
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFBundleCreate(allocator: Ref, url: Ref) -> Ref;
    fn CFBundleCopyBundleLocalizations(bundle: Ref) -> Ref;
    fn CFBundleCopyLocalizedStringForLocalizations(
        bundle: Ref,
        key: Ref,
        otherwise: Ref,
        table: Ref,
        localizations: Ref,
    ) -> Ref;
    fn CFLocaleCopyPreferredLanguages() -> Ref;
}

/// What the bundle in this folder shows under this key, in each language that has a word for it. It is
/// nothing when there is no such bundle.
pub(crate) fn words(folder: &str, key: &str) -> Vec<String> {
    let Some(bundle) = address(folder).and_then(|url| opened(&url)) else { return Vec::new() };
    // SAFETY: a bundle. The list is the caller's.
    let languages = Owned::new(unsafe { CFBundleCopyBundleLocalizations(bundle.value().as_ptr()) });
    let languages = languages.iter().flat_map(|all| all.value().items()).filter_map(Value::text);
    let by_language = |language: String| word(&bundle, "Localizable", key, &strings(&[&language])?);
    languages.filter_map(by_language).collect()
}

/// What the app at this address is called in the user's language, as far as it has words for that.
pub(super) fn names(url: &Owned) -> Vec<String> {
    let (Some(bundle), Some(languages)) = (opened(url), spoken()) else { return Vec::new() };
    let name = |key| word(&bundle, "InfoPlist", key, &languages);
    ["CFBundleDisplayName", "CFBundleName"].into_iter().filter_map(name).collect()
}

/// The user's languages, the one that they like best first.
pub(super) fn spoken() -> Option<Owned> {
    // SAFETY: it takes nothing. The list is the caller's.
    Owned::new(unsafe { CFLocaleCopyPreferredLanguages() })
}

fn opened(url: &Owned) -> Option<Owned> {
    // SAFETY: an address. The bundle is the caller's, or null when nothing is there.
    Owned::new(unsafe { CFBundleCreate(ptr::null(), url.value().as_ptr()) })
}

/// What a table of the bundle has under a key, in the first of these languages that the bundle has.
fn word(bundle: &Owned, table: &str, key: &str, languages: &Owned) -> Option<String> {
    /// What no app shows.
    const NONE: &str = "\u{0}";
    let (table, key, none) = (string(table)?, string(key)?, string(NONE)?);
    // SAFETY: a bundle, three texts and a list of texts. The word is the caller's.
    let word = Owned::new(unsafe {
        CFBundleCopyLocalizedStringForLocalizations(
            bundle.value().as_ptr(),
            key.value().as_ptr(),
            none.value().as_ptr(),
            table.value().as_ptr(),
            languages.value().as_ptr(),
        )
    });
    word?.value().text().filter(|word| word != NONE)
}

#[cfg(test)]
mod tests {
    use super::{address, names, opened, strings, word, words};

    #[test]
    fn a_word_comes_in_every_language_that_has_it() {
        let name = format!("eileen-words-{}.bundle", std::process::id());
        let bundle = std::env::temp_dir().join(name);
        let of = |language: &str, words: &str| {
            let folder = bundle.join(format!("Contents/Resources/{language}.lproj"));
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("Localizable.strings"), words).unwrap();
        };
        of("en", "\"%@ is open\" = \"%@ is open\"; \"Close\" = \"Close\";");
        of("ja", "\"%@ is open\" = \"%@を開いています\";");
        let folder = bundle.to_str().unwrap();
        let mut both = words(folder, "%@ is open");
        both.sort();
        assert_eq!(both, ["%@ is open", "%@を開いています"]);
        assert_eq!(words(folder, "Close"), ["Close"], "Japanese has no word of its own for it");
        assert_eq!(words(folder, "Open"), [""; 0]);
        std::fs::remove_dir_all(&bundle).unwrap();
        assert_eq!(words("/no/such/folder", "Close"), [""; 0]);
    }

    /// The user of this Mac can speak any language, so the test says which.
    #[test]
    fn an_app_is_called_what_people_call_it_in_their_language() {
        let calculator = address("/System/Applications/Calculator.app").unwrap();
        let german = strings(&["de-DE", "en-US"]).unwrap();
        let name = word(&opened(&calculator).unwrap(), "InfoPlist", "CFBundleName", &german);
        assert_eq!(name.as_deref(), Some("Rechner"));
        assert_eq!(names(&address("/no/such/app").unwrap()), [""; 0]);
    }
}
