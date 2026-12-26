//! Whether somebody else may be looking at the screen or listening, or the user at one thing alone.
//!
//! macOS has no answer to "does the user present", nor to "are they in a call". So a film of the screen
//! counts, whoever takes it, an app that fills a whole display, and whoever uses the microphone. While
//! one of them is so, nobody but the user changes a window or the volume (`eileen-desktop`'s `show`).

use std::time::Duration;

use eileen_audio_mac::{AudioProcess, CoreAudioError, audio_processes};
use eileen_platform::PlatformError;

use crate::aside::Aside;
use crate::ffi::{Described, Frame};
use crate::names::is_eileens;

/// How far the edges of a window may be from those of the display that it covers, in points.
const NEAR: f64 = 1.0;

/// How long Core Audio's service has to say who uses the microphone. It takes about ten milliseconds.
const HEARS: Duration = Duration::from_millis(500);

/// There is one such service, whoever asks.
static CORE_AUDIO: Aside = Aside::new();

/// Whether an app's window covers a whole display, the menu bar too. That is so in full-screen mode, and
/// without it for the slides of an app that knows no such mode. It need not be the app in front: slides
/// stay on the projector while the user looks something up beside them.
///
/// Only an app with a place in the Dock counts. Tools that lie over the screen unseen have none.
pub(crate) fn fills_a_display(
    on_screen: &[Described],
    displays: &[Frame],
    is_app: impl Fn(u32) -> bool,
) -> bool {
    let covers = |window: &Described| displays.iter().any(|display| covers(window.frame, *display));
    let shows = |window: &&Described| window.level >= 0 && window.alpha > 0.0 && covers(window);
    on_screen.iter().filter(shows).any(|window| is_app(window.pid))
}

/// Whether the user is in a call, by who uses the microphone. A recording counts too, and a talk with
/// another assistant, which macOS does not tell from a call.
pub(crate) fn is_in_a_call() -> Result<bool, PlatformError> {
    let running = CORE_AUDIO.ask("say who uses the microphone", HEARS, audio_processes)?;
    Ok(running.map_err(unheard)?.iter().any(is_somebody_else))
}

/// Whether a process uses the microphone and is neither a part of macOS nor Eileen, who has it open all
/// day.
fn is_somebody_else(process: &AudioProcess) -> bool {
    let is_hers = process.program.as_deref().is_some_and(is_eileens);
    process.microphone && !process.part_of_macos() && !is_hers
}

/// Why nobody knows who uses the microphone.
fn unheard(error: CoreAudioError) -> PlatformError {
    match error {
        CoreAudioError::Refused { status, .. } => {
            PlatformError::Os { call: "AudioObjectGetPropertyData", code: status.0.into() }
        }
        CoreAudioError::NoDevice | CoreAudioError::NoAccess(_) => {
            PlatformError::Unavailable { what: "who uses the microphone" }
        }
    }
}

fn covers(window: Frame, display: Frame) -> bool {
    window.x <= display.x + NEAR
        && window.y <= display.y + NEAR
        && window.x + window.w >= display.x + display.w - NEAR
        && window.y + window.h >= display.y + display.h - NEAR
}

#[cfg(test)]
mod tests {
    use eileen_audio_mac::{AudioProcess, CoreAudioError, Status};
    use eileen_platform::PlatformError;

    use super::{fills_a_display, is_somebody_else, unheard};
    use crate::ffi::{Described, Frame};

    const LAPTOP: Frame = Frame { x: 0.0, y: 0.0, w: 1512.0, h: 982.0 };
    const PROJECTOR: Frame = Frame { x: 1512.0, y: -98.0, w: 1920.0, h: 1080.0 };
    const APP: u32 = 7;

    fn window(frame: Frame) -> Described {
        Described {
            number: 1,
            pid: APP,
            owner: String::new(),
            level: 0,
            alpha: 1.0,
            frame,
            is_on_screen: true,
        }
    }

    fn fills(window: Described) -> bool {
        let small = Frame { x: 40.0, y: 60.0, w: 700.0, h: 500.0 };
        let others = [Described { pid: 3, ..self::window(small) }, window];
        fills_a_display(&others, &[LAPTOP, PROJECTOR], |pid| pid == APP)
    }

    #[test]
    fn a_window_over_a_whole_display_fills_it() {
        for display in [LAPTOP, PROJECTOR] {
            assert!(fills(window(display)));
            // Slides are above everything else, and can be larger than the display.
            assert!(fills(Described { level: 1_000, ..window(display) }));
            let (x, y, w, h) =
                (display.x - 9.0, display.y - 9.0, display.w + 18.0, display.h + 18.0);
            assert!(fills(window(Frame { x, y, w, h })));
            // Half a point on each side is a rounding.
            let (x, y, w, h) = (display.x + 0.5, display.y + 0.5, display.w - 1.0, display.h - 1.0);
            assert!(fills(window(Frame { x, y, w, h })));
        }
        let both = Frame { x: 0.0, y: -98.0, w: 3432.0, h: 1080.0 };
        assert!(fills(window(both)));
    }

    #[test]
    fn a_maximized_window_a_wallpaper_and_a_tool_that_nobody_sees_do_not() {
        let below_the_menu_bar = Frame { y: 33.0, h: 949.0, ..LAPTOP };
        let above_the_dock = Frame { h: 900.0, ..LAPTOP };
        let beside_the_dock = Frame { w: 1430.0, ..LAPTOP };
        let across = Frame { x: 756.0, ..LAPTOP };
        for frame in [below_the_menu_bar, above_the_dock, beside_the_dock, across] {
            assert!(!fills(window(frame)), "{frame:?}");
        }
        assert!(!fills(Described { level: -1, ..window(LAPTOP) }));
        assert!(!fills(Described { alpha: 0.0, ..window(LAPTOP) }));
        assert!(!fills(Described { pid: 3, ..window(LAPTOP) }));
        assert!(!fills_a_display(&[window(LAPTOP)], &[], |_| true));
    }

    #[test]
    fn anybody_but_eileen_and_macos_at_the_microphone_is_a_call() {
        let siri = "/System/Library/PrivateFrameworks/CoreSpeech.framework/Versions/A/corespeechd";
        for (program, microphone, is_a_call) in [
            (Some("/Applications/zoom.us.app/Contents/MacOS/zoom.us"), true, true),
            (Some("/Applications/zoom.us.app/Contents/MacOS/zoom.us"), false, false),
            (Some("/Applications/Eileen.app/Contents/MacOS/eileen"), true, false),
            (Some("/opt/homebrew/bin/eileen-speech"), true, false),
            (Some(siri), true, false),
            // Nobody knows what it is.
            (None, true, true),
        ] {
            let program = program.map(str::to_owned);
            let process = AudioProcess { pid: 7, bundle: None, program, microphone, output: true };
            assert_eq!(is_somebody_else(&process), is_a_call, "{process:?}");
        }
    }

    #[test]
    fn a_list_that_nobody_gets_is_no_silence() {
        let refused = CoreAudioError::Refused { step: "name a process", status: Status(-50) };
        let call = "AudioObjectGetPropertyData";
        assert_eq!(unheard(refused), PlatformError::Os { call, code: -50 });
        let nobody = PlatformError::Unavailable { what: "who uses the microphone" };
        assert_eq!(unheard(CoreAudioError::NoDevice), nobody);
    }
}
