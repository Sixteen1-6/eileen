//! The HUD on this Mac with nobody behind it. A short story plays the core's part: it goes through
//! what the HUD can show and answers the clicks. It hears nothing, sends nothing anywhere and changes
//! nothing on the Mac.
//!
//! `cargo xtask build -p eileen-hud --example demo` builds it and `target/debug/examples/demo`
//! starts it. With the word `shared` after that, screenshots and screen shares show it too. The
//! terminal gets the lines that the HUD would send to the core, and what macOS says of where each
//! click came from. Only here does a click by the user's own hand say `physical`. One on the
//! microphone has the story wait until the next one. It ends with a question: "Once more" starts it
//! again, and "Enough", the panel's Close and a minute and a half without an answer end the demo, as
//! Control-C in the terminal does at any time. For a program that starts it with a pipe to its
//! input, it ends when that closes.

use std::process::ExitCode;

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod story;

fn main() -> ExitCode {
    use std::io::Write as _;

    let Err(error) = shown::run() else { return ExitCode::SUCCESS };
    match writeln!(std::io::stderr(), "Error: {error}") {
        Ok(()) | Err(_) => ExitCode::FAILURE,
    }
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
mod shown {
    /// The windows are built for macOS alone so far.
    pub(super) const fn run() -> Result<(), &'static str> {
        Err("the HUD has windows only on a Mac with Apple silicon so far")
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod shown {
    use std::error::Error;
    use std::fs::File;
    use std::io::{self, BufRead as _, BufReader, Read, Write};
    use std::os::fd::AsFd as _;
    use std::os::unix::fs::FileTypeExt as _;
    use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};

    use eileen_contracts::hud::HudInputLine;
    use eileen_hud::process::{self, CLICKS};
    use eileen_hud::protocol::{decode_input, encode_state};
    use eileen_hud_mac::MacHudSurface;
    use eileen_stdx::clock::{self, Clock as _};
    use eileen_stdx::thread::spawn_named;
    use eileen_trace::{Console, ProcessKind, TraceConfig};

    use crate::story::Story;

    /// Runs the HUD on this thread, and beside it the story until that ends.
    pub(super) fn run() -> Result<(), Box<dyn Error>> {
        let words: Vec<String> = std::env::args().skip(1).collect();
        if words.iter().any(|word| word != "shared") {
            return Err("the demo takes only the word `shared`".into());
        }
        let config = TraceConfig {
            console: Console::Always,
            console_filter: "info,eileen_hud_mac=debug".to_owned(),
            ..TraceConfig::new(None)
        };
        let _trace = eileen_trace::init(ProcessKind::Hud, &config)?;
        let make = || {
            let mut surface = MacHudSurface::new()?;
            surface.go_by_marks();
            if !words.is_empty() {
                surface.share();
            }
            Ok(surface)
        };
        let (from_story, to_hud) = io::pipe()?;
        let (from_hud, to_story) = io::pipe()?;
        let (click, clicks) = sync_channel(CLICKS);
        if let Some(pipe) = pipe()? {
            let end = click.clone();
            spawn_named("demo-pipe", move || waits(pipe, &end))?;
        }
        spawn_named("demo-clicks", move || reads(from_hud, &click))?;
        spawn_named("demo-story", move || plays(to_hud, &clicks))?;
        let hung = || std::process::abort();
        Ok(process::run(make, from_story, to_story, clock::system(), hung)?)
    }

    /// The demo's input, when it is a pipe from the program that started it.
    fn pipe() -> io::Result<Option<File>> {
        let input = File::from(io::stdin().as_fd().try_clone_to_owned()?);
        let is_pipe = input.metadata()?.file_type().is_fifo();
        Ok(is_pipe.then_some(input))
    }

    /// Waits until that program closes the pipe or is gone, and then has the story end.
    fn waits(mut pipe: File, story: &SyncSender<Option<HudInputLine>>) {
        let _closed = io::copy(&mut pipe, &mut io::sink());
        let _told = story.send(None);
    }

    /// Prints what the HUD sends and hands it to the story, while there is any.
    fn reads(from_hud: impl Read, clicks: &SyncSender<Option<HudInputLine>>) {
        for line in BufReader::new(from_hud).lines().map_while(Result::ok) {
            let printed = writeln!(io::stdout(), "{line}");
            let handed = decode_input(line.as_bytes()).map(|click| clicks.send(Some(click)));
            if printed.is_err() || !matches!(handed, Ok(Ok(()))) {
                return;
            }
        }
    }

    /// Plays the story until its end, or until there is a `None` among the clicks. The HUD ends with
    /// it, since that closes its pipe.
    fn plays(mut to_hud: impl Write, clicks: &Receiver<Option<HudInputLine>>) {
        let now = || clock::system().wall();
        let mut story = Story::new(now());
        while let Ok(line) = encode_state(&story.state)
            && to_hud.write_all(&line).is_ok()
        {
            let goes_on = match clicks.recv_timeout(story.lasts(now())) {
                Ok(Some(HudInputLine { input, physical, .. })) => {
                    story.takes(&input, physical, now())
                }
                Err(RecvTimeoutError::Timeout) => story.goes_on(now()),
                Ok(None) | Err(RecvTimeoutError::Disconnected) => false,
            };
            if !goes_on {
                return;
            }
        }
    }
}
