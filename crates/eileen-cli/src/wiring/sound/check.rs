//! `eileen doctor audio` on a Mac: whether the microphone is allowed, and which programs use a
//! microphone or play sound at this moment, each marked that serves macOS itself and so does not
//! count. A person reads it to see why Eileen stays quiet. It opens no device and asks nothing.
//!
//! It names programs, as `eileen doctor machine` never does: which one it is, is the answer. Its
//! last line says so, since a report is often pasted into a bug report.

use std::io::{self, Write as _};

use eileen_audio_mac::{AudioProcess, CoreAudioError, MicrophoneAccess};
use eileen_contracts::desktop::sanitize;
use eileen_runtime::cli::CliError;

/// The most characters of a program's name that are printed.
const NAME_MOST: usize = 120;

/// Prints the check.
///
/// # Errors
///
/// [`CliError::DoctorOutput`] when it cannot be written.
pub(crate) fn show() -> Result<(), CliError> {
    let access = eileen_audio_mac::microphone_access();
    let own = std::env::current_exe().and_then(|own| own.canonicalize()).unwrap_or_default();
    let text = report(access, eileen_audio_mac::audio_processes(), &own.to_string_lossy());
    io::stdout().lock().write_all(text.as_bytes()).map_err(|e| CliError::DoctorOutput(e.kind()))
}

fn report(
    access: MicrophoneAccess,
    processes: Result<Vec<AudioProcess>, CoreAudioError>,
    own: &str,
) -> String {
    let access = match access {
        MicrophoneAccess::Allowed => "allowed",
        MicrophoneAccess::Undecided => "not asked yet",
        MicrophoneAccess::Denied => "refused",
        MicrophoneAccess::Restricted => "kept from you by a rule on this Mac",
    };
    let mut lines = vec![format!("The microphone, for the app this was started from: {access}")];
    match processes {
        Ok(processes) => {
            let which = |uses: fn(&AudioProcess) -> bool| {
                let named: Vec<String> = processes
                    .iter()
                    .filter(|process| uses(process))
                    .map(|process| name(process, own))
                    .collect();
                if named.is_empty() { "nothing".to_owned() } else { named.join(", ") }
            };
            lines.push(format!("Using a microphone now: {}", which(|process| process.microphone)));
            let playing = which(|process| process.output);
            lines.push(format!("Playing now, silence included: {playing}"));
            lines.push(
                "This names programs you use: leave it out of a bug report if you mind.".into(),
            );
        }
        Err(error) => lines.push(format!("Which programs use sound could not be read: {error}")),
    }
    lines.push(String::new());
    lines.join("\n")
}

/// A program by its bundle identifier, which it chose itself, or its file's name, and its process
/// id; and whether Eileen leaves it out when she tells a call, as she does the one that runs `own`,
/// her own file.
fn name(process: &AudioProcess, own: &str) -> String {
    let file = process.program.as_deref();
    let name = process
        .bundle
        .as_deref()
        .or_else(|| file.and_then(|path| path.rsplit('/').next()))
        .unwrap_or("a program with no name");
    let name = sanitize(name, NAME_MOST).get().replace(['\n', '\t'], " ");
    let left_out = if file == Some(own) {
        ", Eileen herself, not counted"
    } else if process.part_of_macos() {
        ", macOS' own, not counted"
    } else {
        ""
    };
    format!("{name} (process {}{left_out})", process.pid)
}

#[cfg(test)]
mod tests {
    use eileen_audio_mac::{AudioProcess, CoreAudioError, MicrophoneAccess, Status};

    use super::report;

    const OWN: &str = "/opt/eileen/bin/eileen";

    fn process(pid: u32, bundle: Option<&str>, program: Option<&str>) -> AudioProcess {
        let [bundle, program] = [bundle, program].map(|name| name.map(str::to_owned));
        AudioProcess { pid, bundle, program, microphone: true, output: false }
    }

    #[test]
    fn it_tells_who_listens_from_who_plays() {
        let film = process(8, Some("com.example.\u{1b}[31m\nfilm"), Some("/Applications/film"));
        let found = vec![
            AudioProcess { output: true, ..process(7, Some("com.example.call"), None) },
            AudioProcess { microphone: false, output: true, ..film },
            process(9, None, Some("/opt/homebrew/bin/ffmpeg")),
            process(10, None, Some("/usr/libexec/historicalaudiod")),
            process(11, None, Some(OWN)),
            process(12, None, None),
        ];
        assert_eq!(
            report(MicrophoneAccess::Allowed, Ok(found), OWN),
            "The microphone, for the app this was started from: allowed\n\
             Using a microphone now: com.example.call (process 7), ffmpeg (process 9), \
             historicalaudiod (process 10, macOS' own, not counted), eileen (process 11, Eileen \
             herself, not counted), a program with no name (process 12)\n\
             Playing now, silence included: com.example.call (process 7), com.example.[31m film \
             (process 8)\n\
             This names programs you use: leave it out of a bug report if you mind.\n"
        );
    }

    #[test]
    fn nobody_is_not_the_same_as_not_known() {
        let nobody = report(MicrophoneAccess::Undecided, Ok(Vec::new()), OWN);
        assert!(nobody.contains("Using a microphone now: nothing\n"), "{nobody}");
        let refused = CoreAudioError::Refused { step: "list the processes", status: Status(-50) };
        let unknown = report(MicrophoneAccess::Undecided, Err(refused), OWN);
        assert!(unknown.contains("could not be read: Core Audio did not list"), "{unknown}");
        assert!(!unknown.contains("nothing"), "{unknown}");
    }
}
