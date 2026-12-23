//! `eileen run` with the Linux shell and the runtime's servers, as the Linux arm of `eileen-cli`'s
//! wiring composes them, started in a helper process on the private bus and stopped at SIGINT:
//! the desktop lane's `linux_session::run` without a logind session, its sockets in a runtime
//! folder of the test's own. `tests/common/eileen_run.rs` says how the helper runs and what the
//! test checks.
//!
//! `e2e` runs the real `eileen` binary with slice S1's stubs the same way, in a runtime folder of
//! its own and with its Linux shell (#457) on the private bus: the desktop lane's
//! `linux_session::conversation` without a logind session. `tests/common/conversation.rs` says
//! what it runs and checks. Two more cases play the desktop the lane's session lacks, with the
//! tray watcher of `tray` and the `GlobalShortcuts` portal of `shortcuts`, and mute the run: with
//! the mute hotkey once it has given its answers, whose second press unmutes it, and with the
//! tray's mute item as soon as it registers. Each waits for the tray to show the core's mute, or
//! the microphone on again, which reach it only from the core's snapshot, then stops the run with
//! the same checks of what it leaves. nextest runs the cases of a module named `e2e` one at a time
//! with a longer slow-timeout (`.config/nextest.toml`), since the recording alone lasts 11 s, so
//! only the first two cases wait for the answers. What counts as those among the console's lines is
//! `console_lines`' to test, with no program. `core_mute` does the same with the core in the
//! test's own process.

use std::fs;

use eileen_dbus_linux::testing::PrivateBus;

use crate::core_ports;

#[path = "../common/conversation.rs"]
mod conversation;
#[path = "../common/eileen_run.rs"]
mod eileen_run;
#[path = "../common/on_bus.rs"]
mod on_bus;

use eileen_run::{Home, Running};

/// The helper the test starts.
const HELPER: &str = "run_stop::helper";

#[tokio::test]
async fn eileen_run_with_the_linux_shell_stops_at_sigint_and_leaves_nothing() {
    let bus = PrivateBus::start();
    let home = Home::new("run-stop");
    let runtime_dir = home.path().join("run");
    fs::create_dir_all(&runtime_dir).unwrap();
    let mut run = Running::start(HELPER, home.path(), bus.address(), Some(&runtime_dir));
    let pipes = run.wired(&runtime_dir).await;
    run.on_bus(&bus.connect().await).await;
    run.stops_at_sigint(&runtime_dir, &pipes).await;
}

/// A helper's side: nothing unless a test started this binary as one. A plain test, since
/// `eileen run` builds its runtime itself.
#[test]
fn helper() {
    eileen_run::helper(core_ports::ports);
}

/// What `conversation.rs` makes of the lines a run's console prints, from lines written here: no
/// program runs, and the clock is paused.
mod console_lines {
    use std::future::pending;
    use std::time::Duration;

    use eileen_runtime::cli::OWNER_PIPE;
    use tokio::time::{Instant, advance};

    use super::conversation::{HANG, Line, answered, refused};

    /// Lines of a console that also says what Eileen is doing, as #900 has it.
    const STARTING: &str = "eileen starting: speech and the brain load first, up to a minute";
    const LISTENING: &str = "mic    listening: say her name, then what you want";
    const READY: &str = "brain  ready: claude-haiku-5-5";
    /// The four answers, in order.
    const ASKS_THE_TIME: &str = "heard  Eileen, what time is it?";
    const TIME: &str = "says   It's 3:05 pm.";
    const ASKS_THE_BRAIN: &str = "heard  Eileen, when is my next meeting?";
    const BRAIN: &str = "says   It is half past three.";

    /// What `answered` makes of a console that prints `lines` and then nothing more.
    async fn read(lines: &[&str]) -> Result<(), Vec<Line>> {
        let mut lines = lines.iter();
        answered(async || match lines.next() {
            Some(line) => Ok((*line).to_owned()),
            None => pending().await,
        })
        .await
    }

    /// The lines read before the one that failed, and that one.
    fn split(read: Result<(), Vec<Line>>) -> (Vec<String>, Line) {
        let mut lines = read.expect_err("not the answers");
        let failed = lines.pop().unwrap();
        (lines.into_iter().map(Result::unwrap).collect(), failed)
    }

    #[tokio::test(start_paused = true)]
    async fn the_answers_alone_are_the_answers() {
        assert_eq!(read(&[ASKS_THE_TIME, TIME, ASKS_THE_BRAIN, BRAIN]).await, Ok(()));
    }

    #[tokio::test(start_paused = true)]
    async fn the_consoles_other_lines_pass_before_and_between_the_answers() {
        let lines = [
            STARTING,
            LISTENING,
            ASKS_THE_TIME,
            TIME,
            READY,
            ASKS_THE_BRAIN,
            "brain  still starting: the answer comes once it is ready",
            BRAIN,
        ];
        assert_eq!(read(&lines).await, Ok(()));
    }

    #[tokio::test(start_paused = true)]
    async fn talk_that_is_not_the_next_answer_fails_at_once_with_every_line_read() {
        for talk in [
            &[ASKS_THE_TIME, "says   Sorry, I could not get an answer to that."][..],
            &[ASKS_THE_TIME, TIME, ASKS_THE_BRAIN, "says   It is half past four."],
            // Out of order, twice, and with one left out.
            &[TIME],
            &[ASKS_THE_BRAIN],
            &[ASKS_THE_TIME, ASKS_THE_TIME],
            &[ASKS_THE_TIME, TIME, BRAIN],
            &[ASKS_THE_TIME, TIME, ASKS_THE_BRAIN, TIME],
        ] {
            let (wrong, right) = talk.split_last().unwrap();
            let before = [&[STARTING, LISTENING], right, &[READY]].concat();
            let start = Instant::now();
            // The right answers after it do not make up for it.
            let after = [wrong, ASKS_THE_TIME, TIME, ASKS_THE_BRAIN, BRAIN];
            let (passed, failed) = split(read(&[&before[..], &after[..]].concat()).await);
            assert_eq!(
                (passed, failed),
                (before.iter().map(ToString::to_string).collect(), Ok(wrong.to_string()))
            );
            assert_eq!(start.elapsed(), Duration::ZERO, "at once");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_missing_answer_fails_after_hang_however_many_other_lines_come() {
        // Nothing more comes.
        let start = Instant::now();
        let (passed, failed) = split(read(&[STARTING, ASKS_THE_TIME, TIME, READY]).await);
        assert_eq!(passed, [STARTING, ASKS_THE_TIME, TIME, READY]);
        assert!(failed.is_err() && start.elapsed() >= HANG, "{failed:?}");
        // A line each second for ever, and an answer now and then.
        let start = Instant::now();
        let mut said = [ASKS_THE_TIME, TIME, ASKS_THE_BRAIN].into_iter();
        let mut count = 0;
        let read = answered(async || {
            advance(Duration::from_secs(1)).await;
            count += 1;
            assert!(count < 1_000, "it reads on past its bound");
            let answer = if count % 15 == 0 { said.next() } else { None };
            Ok(answer.unwrap_or(READY).to_owned())
        });
        let (passed, failed) = split(read.await);
        assert!(failed.is_err() && passed.contains(&TIME.to_owned()), "{failed:?}: {passed:?}");
        assert_eq!(start.elapsed(), HANG, "all the answers within it");
    }

    #[tokio::test(start_paused = true)]
    async fn a_run_refused_the_owners_pipe_is_told_from_one_that_ended_otherwise() {
        let held = format!("eileen ended: cannot serve {OWNER_PIPE}: it is in use");
        let ended = async |lines: &[&str], why: &str| {
            let mut lines = lines.iter().map(|line| Ok((*line).to_owned())).collect::<Vec<Line>>();
            lines.push(Err(why.to_owned()));
            let mut lines = lines.into_iter();
            answered(async || lines.next().unwrap()).await.unwrap_err()
        };
        assert_eq!(refused(&ended(&[], &held).await), Some(held.as_str()));
        assert_eq!(refused(&ended(&[STARTING], &held).await), Some(held.as_str()));
        assert_eq!(refused(&ended(&[STARTING, ASKS_THE_TIME], &held).await), None);
        assert_eq!(refused(&ended(&[STARTING], "eileen ended: ").await), None);
    }
}

mod e2e {
    use std::ffi::OsStr;
    use std::future::Future;
    use std::path::Path;

    use eileen_dbus_linux::Signals;
    use eileen_dbus_linux::testing::PrivateBus;
    use eileen_shell_linux::TraySettings;
    use tokio::sync::mpsc;
    use tokio::time::timeout;

    use super::conversation::{Folder, HANG, Process, Run, Sockets, programs};
    use crate::shell_component::{MUTED, shown};
    use crate::shortcuts::{Bind, FakeShortcuts, Modes, Report, listed, press_at, serve_portal};
    use crate::tray::{ITEM, ITEM_PATH, Registration, Rig};

    #[tokio::test]
    async fn eileen_with_stubs_answers_and_stops_at_sigint_leaving_no_socket_or_speech_process() {
        let Some(programs) = programs() else { return };
        let bus = PrivateBus::start();
        let folder = Folder::new("it", &programs);
        let runtime_dir = folder.file("run");
        let mut sockets = Sockets::before(&runtime_dir);
        let mut run = folder.starts(&envs(&runtime_dir, &bus));
        run.answers().await.unwrap();
        run.on_bus(&bus.connect().await).await;
        let (speech, brains) = (run.speech().await, run.brains().await);
        // The runtime folder is the test's own, so the owner's pipe there is this run's, and
        // whatever the stop leaves there is the run's too.
        sockets.found(true, &speech);
        sockets.close_a_silent_caller(&speech).await;
        for brain in &brains {
            brain.refuses_an_outsiders_hook(&folder).await;
        }
        run.reaps_orphans(&folder).await;
        let hooks = brains.len();
        stops_leaving_nothing(run, &sockets, speech, brains).await;
        folder.knew_outsiders(hooks);
        folder.spoke();
    }

    #[test]
    fn the_mute_hotkey_mutes_eileen_after_its_answers_and_the_tray_shows_it() {
        let Some(programs) = programs() else { return };
        let mut rig = bounded_rig();
        // The test's streams drop inside the runtime's context, a panicking test's included.
        let runtime = rig.runtime.handle().clone();
        let _context = runtime.enter();
        let mut registrations = rig.watcher();
        let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
        let portal = rig.runtime.block_on(serve_portal(&rig.bus, fake));
        let folder = Folder::new("hotkey", &programs);
        let runtime_dir = folder.file("run");
        let mut sockets = Sockets::before(&runtime_dir);
        let mut run = folder.starts(&envs(&runtime_dir, &rig.bus));
        let bind = within(&rig, "bind of the mute hotkey", bound(&mut reports));
        let mute = [("hotkey-1", Some("Mute microphone"), Some("CTRL+ALT+m"))];
        assert_eq!(bind.shortcuts, listed(&mute), "the default mute chord alone");
        let mut tray = Tray::registered(&rig, &mut registrations);
        rig.runtime.block_on(run.answers()).unwrap();
        let (speech, brains) =
            rig.runtime.block_on(async { (run.speech().await, run.brains().await) });
        sockets.found(true, &speech);
        // The second press's time is an hour after the first's, by the portal's clock, so that a
        // loaded machine does not make it late, which would leave the run muted.
        let presses = |time: u64| {
            for member in ["Activated", "Deactivated"] {
                let (caller, session) = (&bind.caller, &bind.session);
                let press = press_at(&portal, caller, member, session, mute[0].0, time);
                rig.runtime.block_on(press);
            }
        };
        presses(1_000);
        tray.shows_the_mute(&rig);
        presses(3_601_000);
        tray.shows_the_microphone_on(&rig);
        rig.runtime.block_on(stops_leaving_nothing(run, &sockets, speech, brains));
        folder.spoke();
    }

    #[test]
    fn the_trays_mute_item_mutes_eileen_as_soon_as_it_registers() {
        let Some(programs) = programs() else { return };
        let mut rig = bounded_rig();
        let runtime = rig.runtime.handle().clone();
        let _context = runtime.enter();
        let mut registrations = rig.watcher();
        let folder = Folder::new("tray", &programs);
        let runtime_dir = folder.file("run");
        let mut sockets = Sockets::before(&runtime_dir);
        let run = folder.starts(&envs(&runtime_dir, &rig.bus));
        let mut tray = Tray::registered(&rig, &mut registrations);
        let (_revision, menu) = rig.layout(&tray.item, 0, -1);
        assert_eq!(menu.labels(), ["Mute microphone"], "the mute item alone");
        rig.menu_event(&tray.item, menu.children[0].id, "clicked")
            .expect("the item takes the click");
        tray.shows_the_mute(&rig);
        // The core has stepped the mute, so the run is past its wiring, and it listens for SIGINT
        // from before that (#679).
        let (speech, brains) =
            rig.runtime.block_on(async { (run.speech().await, run.brains().await) });
        sockets.found(true, &speech);
        rig.runtime.block_on(stops_leaving_nothing(run, &sockets, speech, brains));
    }

    /// A rig whose host's calls each fail after [`HANG`], since the item it reads is in another
    /// process, the run's.
    fn bounded_rig() -> Rig {
        let mut rig = Rig::new();
        let host = rig.runtime.block_on(rig.bus.connect_within(HANG));
        // The connection it replaces drops inside the runtime's context.
        let runtime = rig.runtime.handle().clone();
        let _context = runtime.enter();
        rig.host = Some(host);
        rig
    }

    /// The environment that gives a run `runtime_dir` for its runtime folder and `bus` for its
    /// session bus.
    fn envs<'a>(runtime_dir: &'a Path, bus: &'a PrivateBus) -> [(&'static str, &'a OsStr); 2] {
        [
            ("XDG_RUNTIME_DIR", runtime_dir.as_os_str()),
            ("DBUS_SESSION_BUS_ADDRESS", OsStr::new(bus.address())),
        ]
    }

    /// Stops the run at SIGINT, and expects it to end well with none of its pipes' files left,
    /// nor anything else in its runtime folder's `eileen` folder, `speech` gone and each of
    /// `brains` ended.
    async fn stops_leaving_nothing(
        run: Run,
        sockets: &Sockets,
        speech: Vec<Process>,
        brains: Vec<Process>,
    ) {
        run.stops().await;
        sockets.none_left();
        for process in speech {
            process.is_gone();
        }
        for brain in brains {
            brain.has_ended().await;
        }
    }

    /// What `wait` brings on the rig's runtime, the test failing without `what` past [`HANG`].
    fn within<T>(rig: &Rig, what: &str, wait: impl Future<Output = T>) -> T {
        let waited = rig.runtime.block_on(async { timeout(HANG, wait).await });
        waited.unwrap_or_else(|_| panic!("no {what} in {HANG:?}"))
    }

    /// The first bind the portal reports, passing over its other reports.
    async fn bound(reports: &mut mpsc::Receiver<Report>) -> Bind {
        loop {
            if let Report::Bound(bind) = reports.recv().await.unwrap() {
                return bind;
            }
        }
    }

    /// The run's tray item as a host reads it, with its `NewIcon` and `NewToolTip` signals.
    struct Tray {
        item: String,
        icons: Signals,
        tooltips: Signals,
    }

    impl Tray {
        /// The item `registrations` reports next, which shows the microphone on, as a fresh core
        /// has it.
        fn registered(rig: &Rig, registrations: &mut mpsc::Receiver<Registration>) -> Self {
            let registered = within(rig, "tray item", registrations.recv());
            let Registration { service: item, icon, .. } = registered.unwrap();
            assert_eq!(icon, Some(TraySettings::default().icon), "the microphone on, at the start");
            let icons = rig.signals(&item, ITEM_PATH, ITEM, "NewIcon");
            let tooltips = rig.signals(&item, ITEM_PATH, ITEM, "NewToolTip");
            Self { item, icons, tooltips }
        }

        /// Waits until the item is drawn again, and expects the core's mute.
        fn shows_the_mute(&mut self, rig: &Rig) {
            let muted = (TraySettings::default().muted_icon, MUTED.to_owned());
            assert_eq!(self.redrawn(rig), muted, "the tray shows the core's mute");
        }

        /// Waits until the item is drawn again, and expects the microphone on.
        fn shows_the_microphone_on(&mut self, rig: &Rig) {
            let on = (TraySettings::default().icon, String::new());
            assert_eq!(self.redrawn(rig), on, "the tray shows the core's microphone on");
        }

        /// Waits until the item has a new icon and a new tooltip, and answers what it shows.
        fn redrawn(&mut self, rig: &Rig) -> (String, String) {
            let redrawn = async { (self.icons.next().await, self.tooltips.next().await) };
            let (icon, tooltip) = within(rig, "new icon and tooltip on the tray", redrawn);
            assert!(icon.is_some() && tooltip.is_some(), "the test's connection to the bus ended");
            shown(rig, &self.item)
        }
    }
}
