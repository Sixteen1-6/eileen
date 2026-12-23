//! The `MediaSessions` conformance suite (`tests/conformance/`, docs/LINUX.md section 6) on
//! `LinuxMedia` against the session's real player: mpv with its MPRIS plugin, which `session.sh`
//! starts paused. The stage plays and pauses mpv as its user would, through a session connection of
//! the test's own on a runtime of its own, and reads what mpv shows from mpv itself, apart from the
//! client under test, its text sanitized as any app's. It leaves mpv paused when it drops, a
//! panicking test's included, as the next test expects to find it.
//!
//! What the stage lacks the session lacks: a second player, a record of the calls mpv received
//! (it reports what it does), and a player that may quit, since every test after needs mpv. A case
//! that needs one of these is unchecked from that step on and says so in the run's log; every
//! other step runs against mpv. `apps` and `recent_sources` run the `Apps` and `RecentSources`
//! suites in the session too, and `user_manager` the `Apps` cases that start an app against the
//! runner's own systemd user manager, each saying what it uses and lacks there.

use std::collections::HashMap;
use std::future::Future;

use eileen_apps_linux::LinuxMedia;
use eileen_contracts::desktop::sanitize;
use eileen_contracts::tools::apps::MediaAction;
use eileen_dbus_linux::{Bridge, session_bus};
use zbus::{OwnedVariant, Variant};

use suite::{MediaStage, Shown};
use verdict::{Lacks, Verdict};

#[path = "../conformance/verdict.rs"]
#[expect(unreachable_pub, reason = "the suites' items are public in eileen-platform, their home")]
mod verdict;

#[path = "../conformance/media_sessions.rs"]
#[expect(unreachable_pub, reason = "the suites' items are public in eileen-platform, their home")]
mod suite;

#[path = "../conformance/apps.rs"]
#[expect(unreachable_pub, reason = "the suites' items are public in eileen-platform, their home")]
mod apps_suite;

#[path = "../conformance/recent_sources.rs"]
#[expect(unreachable_pub, reason = "the suites' items are public in eileen-platform, their home")]
mod recent_suite;

mod apps;
mod recent_sources;
mod user_manager;

/// mpv's bus name, its object, its two interfaces and the interface of their properties.
const MPV: &str = "org.mpris.MediaPlayer2.mpv";
const OBJECT: &str = "/org/mpris/MediaPlayer2";
const ROOT: &str = "org.mpris.MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// How much of a player's text a `MediaState` keeps, once sanitized, as `eileen-contracts` asks of
/// another app's text.
const MAX_TEXT_CHARS: usize = 512;

/// What the session lacks, as the cases' verdicts name it.
const ONE_PLAYER: &str = "a second player: the session runs one, mpv";
const NO_CALL_RECORD: &str = "a record of the calls a player received: mpv reports what it does";
const MPV_STAYS: &str = "a player that may quit: mpv serves the other cases and the next tests";

/// `LinuxMedia` on a bridge to the session bus, and mpv, driven and read through a connection of
/// the test's own.
struct RealPlayer {
    media: LinuxMedia,
    runtime: tokio::runtime::Runtime,
    /// `None` only while the stage drops.
    session: Option<zbus::Connection>,
    opened: bool,
}

impl RealPlayer {
    fn new() -> Self {
        let runtime =
            tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build();
        let runtime = runtime.unwrap();
        let session = Some(runtime.block_on(session_bus()).unwrap());
        Self { media: LinuxMedia::new(Bridge::start().unwrap()), runtime, session, opened: false }
    }

    /// Runs `work` on the test's own connection, inside its runtime.
    fn run<T, F: Future<Output = T>>(&self, work: impl FnOnce(zbus::Connection) -> F) -> T {
        self.runtime.block_on(work(self.session.clone().unwrap()))
    }

    /// One of mpv's properties, read alone with `Get`.
    fn property(&self, interface: &'static str, name: &'static str) -> OwnedVariant {
        self.run(|session| async move {
            let reply = session
                .call_method(Some(MPV), OBJECT, Some(PROPERTIES), "Get", &(interface, name))
                .await
                .unwrap();
            reply.body().deserialize::<OwnedVariant>().unwrap()
        })
    }

    /// Calls the `Player` method `method` of mpv, as its user's own controls do.
    fn press(&self, method: &'static str) {
        self.run(|session| async move {
            session.call_method(Some(MPV), OBJECT, Some(PLAYER), method, &()).await.unwrap();
        });
    }
}

impl Drop for RealPlayer {
    fn drop(&mut self) {
        // Paused, as session.sh started it; the connection ends inside its runtime's context.
        if let Some(session) = self.session.take() {
            let pause = session.call_method(Some(MPV), OBJECT, Some(PLAYER), "Pause", &());
            let _ignored = self.runtime.block_on(pause);
            let _context = self.runtime.enter();
            drop(session);
        }
    }
}

impl MediaStage for RealPlayer {
    type Media = LinuxMedia;

    fn media(&self) -> &LinuxMedia {
        &self.media
    }

    fn open(&mut self) -> Result<Shown, Lacks> {
        if self.opened {
            return Err(Lacks(ONE_PLAYER));
        }
        self.opened = true;
        let status = String::try_from(self.property(PLAYER, "PlaybackStatus")).unwrap();
        let metadata = self.property(PLAYER, "Metadata");
        let metadata = HashMap::<String, OwnedVariant>::try_from(metadata).unwrap();
        let title = metadata.get("xesam:title").and_then(|title| text(title)).unwrap_or_default();
        let app = String::try_from(self.property(ROOT, "Identity")).unwrap();
        Ok(Shown {
            session: MPV.to_owned(),
            app: sanitize(&app, MAX_TEXT_CHARS).into_inner(),
            title: sanitize(&title, MAX_TEXT_CHARS).into_inner(),
            playing: status == "Playing",
        })
    }

    fn app_plays(&mut self, _session: &str, playing: bool) -> Result<(), Lacks> {
        self.press(if playing { "Play" } else { "Pause" });
        Ok(())
    }

    fn app_obeys(&mut self, _session: &str) -> Result<(), Lacks> {
        // mpv does what it is sent by itself.
        Ok(())
    }

    fn received(&mut self, _session: &str) -> Result<Vec<MediaAction>, Lacks> {
        Err(Lacks(NO_CALL_RECORD))
    }

    fn close(&mut self, _session: &str) -> Result<(), Lacks> {
        Err(Lacks(MPV_STAYS))
    }

    fn unlisted(&self) -> String {
        "org.mpris.MediaPlayer2.eileen_absent".to_owned()
    }
}

/// The text a metadata value holds, inside any variants around it; `None` for any other value.
fn text(value: &Variant<'_>) -> Option<String> {
    if let Variant::Variant(inner) = value {
        return text(inner);
    }
    if let Variant::Str(text) = value { Some(text.as_str().to_owned()) } else { None }
}

/// Asserts that a case found `expected`, and says in the run's log what the session lacked.
fn judged(found: &Verdict, expected: &Verdict) {
    if let Verdict::Unchecked(lacks) = found {
        eprintln!("unchecked from the step that needs {lacks}");
    }
    assert_eq!(found, expected, "the case's verdict in the session");
}

#[test]
fn sessions_lists_every_session_the_os_lists() {
    let found = suite::sessions_lists_every_session_the_os_lists(&mut RealPlayer::new());
    judged(&found, &Verdict::Kept);
}

#[test]
fn sessions_leaves_out_a_closed_session() {
    let found = suite::sessions_leaves_out_a_closed_session(&mut RealPlayer::new());
    judged(&found, &Verdict::Unchecked(MPV_STAYS));
}

#[test]
fn control_sends_each_action_to_the_session() {
    let found = suite::control_sends_each_action_to_the_session(&mut RealPlayer::new());
    judged(&found, &Verdict::Unchecked(NO_CALL_RECORD));
}

#[test]
fn control_of_a_session_the_os_does_not_list_is_not_found() {
    let mut stage = RealPlayer::new();
    let found = suite::control_of_a_session_the_os_does_not_list_is_not_found(&mut stage);
    judged(&found, &Verdict::Kept);
}

#[test]
fn subscribe_calls_the_sink_with_a_change_the_app_makes() {
    let mut stage = RealPlayer::new();
    let found = suite::subscribe_calls_the_sink_with_a_change_the_app_makes(&mut stage);
    judged(&found, &Verdict::Kept);
}

#[test]
fn a_control_is_confirmed_by_the_next_change() {
    let found = suite::a_control_is_confirmed_by_the_next_change(&mut RealPlayer::new());
    judged(&found, &Verdict::Kept);
}

#[test]
fn dropping_the_subscription_ends_its_calls() {
    let found = suite::dropping_the_subscription_ends_its_calls(&mut RealPlayer::new());
    judged(&found, &Verdict::Kept);
}
