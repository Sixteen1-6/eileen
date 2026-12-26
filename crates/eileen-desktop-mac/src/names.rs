//! What a process is called, from the path of its program.

/// The name that the user knows an app by: that of its folder, without `.app`. The program inside can
/// be called something else, as `Electron` is in Visual Studio Code. A program that is not an app's own
/// goes by its file.
pub(crate) fn process(program: &str) -> &str {
    let mut parts = program.rsplit('/');
    let file = parts.next().unwrap_or(program);
    let mut folder = parts.next().unwrap_or_default();
    // An app made for an iPhone has its program beside its `Info.plist`.
    if folder == "MacOS" && parts.next() == Some("Contents") {
        folder = parts.next().unwrap_or_default();
    }
    folder.strip_suffix(".app").filter(|app| !app.is_empty()).unwrap_or(file)
}

/// Whether a program is one of Eileen's own.
pub(crate) fn is_eileens(program: &str) -> bool {
    let file = program.rsplit('/').next().unwrap_or(program);
    file == "eileen" || file.starts_with("eileen-")
}

#[cfg(test)]
mod tests {
    use super::{is_eileens, process};

    #[test]
    fn an_app_goes_by_its_folder_and_any_other_program_by_its_file() {
        for (program, name) in [
            ("/System/Applications/TextEdit.app/Contents/MacOS/TextEdit", "TextEdit"),
            ("/Applications/Visual Studio Code.app/Contents/MacOS/Electron", "Visual Studio Code"),
            (
                "/System/Volumes/Preboot/Cryptexes/App/System/Applications/Safari.app/Contents/\
                 MacOS/Safari",
                "Safari",
            ),
            // The innermost app, whose own program it is.
            (
                "/Applications/Slack.app/Contents/Frameworks/Slack Helper (GPU).app/Contents/MacOS/\
                 Slack Helper (GPU)",
                "Slack Helper (GPU)",
            ),
            ("/Applications/Pocket.app/Wrapper/Pocket.app/Pocket", "Pocket"),
            // Programs inside an app that are not its own.
            ("/Applications/IDEA.app/Contents/jbr/Contents/Home/bin/java", "java"),
            ("/Applications/Tool.app/Contents/Helpers/MacOS/tool", "tool"),
            // Where the system asks for a password or a finger.
            (
                "/System/Library/Frameworks/Security.framework/Versions/A/MachServices/\
                 SecurityAgent.bundle/Contents/MacOS/SecurityAgent",
                "SecurityAgent",
            ),
            (
                "/System/Library/CoreServices/loginwindow.app/Contents/MacOS/loginwindow",
                "loginwindow",
            ),
            ("/usr/bin/python3", "python3"),
            ("/tmp/.app/Contents/MacOS/hidden", "hidden"),
            ("name", "name"),
            ("", ""),
        ] {
            assert_eq!(process(program), name, "{program}");
        }
    }

    #[test]
    fn eileens_programs_are_known_wherever_they_are() {
        for (program, is) in [
            ("/Applications/Eileen.app/Contents/MacOS/eileen", true),
            ("/Users/me/eileen/target/debug/eileen-hud", true),
            ("eileen-desktop", true),
            ("/Applications/Eileen.app/Contents/MacOS/other", false),
            ("/Applications/eileens-notes.app/Contents/MacOS/eileens-notes", false),
            ("/Users/me/eileen/notes", false),
        ] {
            assert_eq!(is_eileens(program), is, "{program}");
        }
    }
}
