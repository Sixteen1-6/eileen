//! Which processes capture or play now, and which of them are no other program's: macOS' own
//! listeners, and Eileen's.
//!
//! The listener for "Hey Siri" captures while the speakers play, and `historicalaudiod` always
//! does. Neither can be told by its bundle identifier alone, which can be missing, so the folder of
//! its file decides. `FaceTime`, Phone and Safari capture and play through services in those same
//! folders, which count as apps. A sound tool, such as an equalizer, captures what the computer
//! plays from a device of its own making for as long as it runs: that is no microphone. Reading the processes asks `coreaudiod`, with no limit on how long
//! that takes, so whoever calls this puts one on it.

use crate::{CoreAudioError, ffi};

/// Folders that only macOS itself writes. What runs from them serves the system: the listener for
/// "Hey Siri" holds a microphone open while the speakers play, another keeps one open for good, and
/// one plays the alert sounds.
const SYSTEM_FOLDERS: [&str; 3] = ["/System/", "/usr/libexec/", "/usr/sbin/"];

/// Where macOS keeps its own apps, such as Music, inside one of those folders.
const SYSTEM_APPS: &str = "/System/Applications/";

/// Another way to write the folder of everything that is not macOS' own.
const DATA_VOLUME: &str = "/System/Volumes/Data";

/// Processes of macOS that capture and play for an app, by their bundle identifier or their
/// file's name: a web page's in Safari and every other `WebKit` app, and `FaceTime`'s and Phone's.
const CARRIERS: [&str; 3] = ["com.apple.WebKit.GPU", "com.apple.avconferenced", "avconferenced"];

/// A process that captures or plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioProcess {
    /// Its process id. An app often runs its audio in a helper process of its own.
    pub pid: u32,
    /// Its bundle identifier, such as `com.google.Chrome.helper`; `None` for a program that is in
    /// no bundle, as a command line tool is.
    pub bundle: Option<String>,
    /// The path of the file that it runs; `None` when it ended meanwhile.
    pub program: Option<String>,
    /// It has a stream open on a microphone. One that captures only what a program plays, from a
    /// device that a program made, has none.
    pub microphone: bool,
    /// It has a stream open to play, which may be silent.
    pub output: bool,
}

impl AudioProcess {
    /// Whether it serves macOS itself, as the listener for "Hey Siri" does, so it is no app in a
    /// call and none that plays. The file decides, since a service that `launchd` started again can
    /// lose its bundle identifier and some never have one; without the file the identifier does.
    #[must_use]
    pub fn part_of_macos(&self) -> bool {
        let file = self.program.as_deref().and_then(|path| path.rsplit('/').next());
        let names = [self.bundle.as_deref(), file];
        if names.into_iter().flatten().any(|name| CARRIERS.contains(&name)) {
            return false;
        }
        match self.program.as_deref() {
            Some(path) => {
                let path = path.strip_prefix(DATA_VOLUME).unwrap_or(path);
                !path.contains(SYSTEM_APPS)
                    && SYSTEM_FOLDERS.iter().any(|folder| path.starts_with(folder))
            }
            None => self.bundle.as_deref().is_some_and(|name| name.starts_with("com.apple.")),
        }
    }
}

/// What programs other than Eileen and macOS' own services do with sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Elsewhere {
    /// One uses a microphone, as an app in a call does.
    pub microphone: bool,
    /// One has a stream open to play, which may be silent.
    pub playing: bool,
}

/// Every process that captures or plays at this moment, Eileen's own among them: the caller knows
/// which those are. It opens nothing and asks the user nothing.
///
/// # Errors
///
/// When the list cannot be read, as before macOS 14.2. An empty list always means nobody.
pub fn audio_processes() -> Result<Vec<AudioProcess>, CoreAudioError> {
    ffi::processes()
}

/// Whether another program captures or plays at this moment, `own` being the ids of Eileen's
/// processes. It opens nothing and asks the user nothing.
///
/// # Errors
///
/// When the list cannot be read, as before macOS 14.2.
pub fn elsewhere(own: &[u32]) -> Result<Elsewhere, CoreAudioError> {
    Ok(among(&audio_processes()?, own))
}

fn among(running: &[AudioProcess], own: &[u32]) -> Elsewhere {
    let others =
        running.iter().filter(|process| !own.contains(&process.pid) && !process.part_of_macos());
    others.fold(Elsewhere::default(), |found, process| Elsewhere {
        microphone: found.microphone || process.microphone,
        playing: found.playing || process.output,
    })
}

#[cfg(test)]
mod tests {
    use super::{AudioProcess, Elsewhere, among};

    const HEY_SIRI: &str =
        "/System/Library/PrivateFrameworks/CoreSpeech.framework/Versions/A/corespeechd";
    const WEB_PAGE: &str = "/System/Volumes/Preboot/Cryptexes/OS/System/Library/Frameworks/\
                            WebKit.framework/Versions/A/XPCServices/com.apple.WebKit.GPU.xpc/\
                            Contents/MacOS/com.apple.WebKit.GPU";

    fn process(pid: u32, bundle: Option<&str>, program: Option<&str>) -> AudioProcess {
        let [bundle, program] = [bundle, program].map(|name| name.map(str::to_owned));
        AudioProcess { pid, bundle, program, microphone: false, output: false }
    }

    #[test]
    fn what_listens_for_macos_is_no_app() {
        for (bundle, program) in [
            (Some("com.apple.CoreSpeech"), Some(HEY_SIRI)),
            // Started again after a crash, it has no identifier (donethat-electron #18).
            (None, Some(HEY_SIRI)),
            // It captures for good and never has one (Sapphire #176).
            (None, Some("/usr/libexec/historicalaudiod")),
            (Some("com.apple.systemsoundserverd"), Some("/usr/sbin/systemsoundserverd")),
            (Some("com.apple.CoreSpeech"), None),
        ] {
            assert!(process(7, bundle, program).part_of_macos(), "{bundle:?} {program:?}");
        }
    }

    #[test]
    fn an_app_is_one_whoever_made_it_and_whichever_process_captures_for_it() {
        for (bundle, program) in [
            (Some("com.google.Chrome.helper"), Some("/Applications/Google Chrome.app/helper")),
            (Some("com.apple.Music"), Some("/System/Applications/Music.app/Contents/MacOS/Music")),
            (
                Some("com.apple.Safari"),
                Some("/System/Cryptexes/App/System/Applications/Safari.app/Contents/MacOS/Safari"),
            ),
            (Some("com.apple.WebKit.GPU"), Some(WEB_PAGE)),
            (None, Some(WEB_PAGE)),
            (None, Some("/usr/libexec/avconferenced")),
            // A command line tool, which is in no bundle, and a process whose file is not known.
            (None, Some("/opt/homebrew/bin/ffmpeg")),
            (Some("us.zoom.xos"), None),
            (Some("us.zoom.xos"), Some("/System/Volumes/Data/Applications/zoom.us.app/zoom.us")),
            (None, None),
        ] {
            assert!(!process(7, bundle, program).part_of_macos(), "{bundle:?} {program:?}");
        }
    }

    #[test]
    fn neither_eileen_nor_macos_counts_as_another_program() {
        let uses = |pid, program, microphone, output| AudioProcess {
            microphone,
            output,
            ..process(pid, None, Some(program))
        };
        let eileen = "/Applications/Eileen.app/Contents/MacOS/eileen";
        let quiet = [uses(7, eileen, true, true), uses(8, HEY_SIRI, true, true)];
        assert_eq!(among(&quiet, &[7]), Elsewhere::default());
        assert_eq!(among(&quiet, &[]), Elsewhere { microphone: true, playing: true });
        let film =
            [quiet.as_slice(), &[uses(9, "/Applications/VLC.app/VLC", false, true)]].concat();
        assert_eq!(among(&film, &[7]), Elsewhere { microphone: false, playing: true });
        let call = [film.as_slice(), &[uses(10, "/opt/homebrew/bin/ffmpeg", true, false)]].concat();
        assert_eq!(among(&call, &[7]), Elsewhere { microphone: true, playing: true });
    }
}
