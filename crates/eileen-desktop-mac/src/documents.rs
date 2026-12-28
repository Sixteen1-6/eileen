//! Whether the text in a window can be a document of its app's.
//!
//! Such an app learns what has changed from what the user does in the text. A text that Accessibility puts
//! there is no change to it. `TextEdit` closes a new document then without a question, and the text is
//! gone.

/// Apple's apps that keep what is put into them without a question, though they say that they edit
/// documents. A text of Eileen's was there again after they had ended, on macOS 15, 26 and 27.
const KEEPERS: [&str; 3] = ["com.apple.AddressBook", "com.apple.Notes", "com.apple.Stickies"];

/// Whether an app can have documents, by its bundle identifier and its folder. `edits` reads there
/// whether it says that it edits any.
///
/// One of which nobody can read that can have some.
pub(crate) fn has_documents(
    id: Option<&str>,
    folder: Option<&str>,
    edits: impl FnOnce(&str) -> Option<bool>,
) -> bool {
    if id.is_some_and(|id| KEEPERS.contains(&id)) {
        return false;
    }
    folder.filter(|folder| is_open_to_all(folder)).and_then(edits).unwrap_or(true)
}

/// Whether a program can read in this folder without a question to the user. macOS asks them about most of
/// what is in a home folder, and about other disks.
pub(crate) fn is_open_to_all(folder: &str) -> bool {
    let mut parts = folder.split('/').skip(1);
    match parts.next() {
        Some("Users") => parts.nth(1) == Some("Applications"),
        Some("Volumes") => false,
        Some(_) | None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::has_documents;

    #[test]
    fn an_app_has_documents_when_it_edits_some_or_nobody_can_tell() {
        let (id, app) = (Some("com.example.letters"), Some("/Applications/Letters.app"));
        for (edits, has) in [(Some(true), true), (Some(false), false), (None, true)] {
            assert_eq!(has_documents(id, app, |_| edits), has, "{edits:?}");
            assert_eq!(has_documents(None, app, |_| edits), has, "{edits:?}");
        }
        assert!(has_documents(id, None, |_| Some(false)));
    }

    #[test]
    fn apple_s_notes_are_no_documents() {
        for id in ["com.apple.Notes", "com.apple.Stickies", "com.apple.AddressBook"] {
            assert!(!has_documents(Some(id), None, |_| Some(true)), "{id}");
        }
        for id in ["com.apple.TextEdit", "com.apple.ScriptEditor2"] {
            assert!(has_documents(Some(id), None, |_| Some(true)), "{id}");
        }
    }

    #[test]
    fn nobody_reads_where_macos_would_ask_the_user() {
        let is_read = |folder: &str| {
            let mut is_read = false;
            has_documents(None, Some(folder), |read| {
                is_read = read == folder;
                None
            });
            is_read
        };
        for folder in ["/Applications", "/System/Applications", "/Users/ana/Applications", "/opt"] {
            assert!(is_read(&format!("{folder}/Letters.app")), "{folder}");
        }
        for folder in ["/Users/ana/Downloads", "/Users/Applications", "/Volumes/Letters"] {
            assert!(!is_read(&format!("{folder}/Letters.app")), "{folder}");
        }
    }
}
