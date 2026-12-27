//! Whether the text in a window can be a document of its app's.
//!
//! Such an app learns what has changed from what the user does in the text. A text that Accessibility puts
//! there is no change to it. `TextEdit` closes a new document then without a question, and the text is
//! gone.

/// Whether the app in this folder can have documents. `edits` reads whether it says that it edits any.
///
/// One of which nobody can read that can have some.
pub(crate) fn has_documents(
    folder: Option<&str>,
    edits: impl FnOnce(&str) -> Option<bool>,
) -> bool {
    folder.filter(|folder| is_open_to_all(folder)).and_then(edits).unwrap_or(true)
}

/// Whether a program can read in this folder without a question to the user. macOS asks them about most of
/// what is in a home folder, and about other disks.
fn is_open_to_all(folder: &str) -> bool {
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
        let app = Some("/Applications/Letters.app");
        for (edits, has) in [(Some(true), true), (Some(false), false), (None, true)] {
            assert_eq!(has_documents(app, |_| edits), has, "{edits:?}");
        }
        assert!(has_documents(None, |_| Some(false)));
    }

    #[test]
    fn nobody_reads_where_macos_would_ask_the_user() {
        let is_read = |folder: &str| {
            let mut is_read = false;
            has_documents(Some(folder), |read| {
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
