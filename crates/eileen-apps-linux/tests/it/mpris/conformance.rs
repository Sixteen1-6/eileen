//! The `MediaSessions` conformance suite (`tests/conformance/`, docs/LINUX.md section 6) on
//! `LinuxMedia` through a bridge on the private bus, over a fake player that reports what the
//! stage sets and records the calls it receives. The test's thread calls the trait as its caller
//! does, blocking, while the player runs on a runtime of its own (`media`'s `Fakes`); the bridge
//! drops before the player and the bus.

use eileen_apps_linux::LinuxMedia;
use eileen_contracts::tools::apps::MediaAction;
use eileen_dbus_linux::Bridge;
use eileen_dbus_linux::testing::PrivateBus;
use zbus::zvariant::Value;

use super::fake::{Call, Player, Root, calls, interface, track_path};
use super::media::Fakes;
use crate::conformance::suite::{self, MediaStage, Shown};
use crate::conformance::verdict::{Lacks, Verdict};

/// The player the stage opens: its bus name, its name for itself and its track.
const PLAYER: &str = "org.mpris.MediaPlayer2.conformance";
const IDENTITY: &str = "Conformance Player";
const TRACK: &str = "/org/eileen/Track/conformance";

/// `LinuxMedia` on a private bus with one fake player, once opened, and how many of the calls
/// the player received it has done.
struct OnFakePlayers {
    media: LinuxMedia,
    fakes: Fakes,
    bus: PrivateBus,
    opened: bool,
    done: usize,
}

impl OnFakePlayers {
    fn new() -> Self {
        let bus = PrivateBus::start();
        let media = LinuxMedia::new(Bridge::on_private_bus(&bus).unwrap());
        Self { media, fakes: Fakes::start(), bus, opened: false, done: 0 }
    }

    /// The calls the player `session` has received.
    fn calls(&self, session: &str) -> Vec<Call> {
        self.fakes.run(calls(self.fakes.player(session)))
    }
}

impl MediaStage for OnFakePlayers {
    type Media = LinuxMedia;

    fn media(&self) -> &LinuxMedia {
        &self.media
    }

    fn open(&mut self) -> Result<Shown, Lacks> {
        if self.opened {
            return Err(Lacks("a second player: the stage opens one"));
        }
        self.opened = true;
        let metadata = vec![
            ("mpris:trackid", track_path(TRACK)),
            ("xesam:title", Value::from("Song One")),
            ("xesam:artist", Value::from(vec!["Ada"])),
            ("mpris:length", Value::I64(240_000_000)),
        ];
        let root = Root { identity: Some(IDENTITY), desktop_entry: None };
        self.fakes.serve(&self.bus, PLAYER, root, Player::new("Paused", metadata, Some(0)));
        let (app, title) = (IDENTITY.to_owned(), "Song One".to_owned());
        Ok(Shown { session: PLAYER.to_owned(), app, title, playing: false })
    }

    fn app_plays(&mut self, session: &str, playing: bool) -> Result<(), Lacks> {
        self.fakes.set_status(session, if playing { "Playing" } else { "Paused" });
        Ok(())
    }

    fn app_obeys(&mut self, session: &str) -> Result<(), Lacks> {
        let status = self
            .fakes
            .run(async { interface(self.fakes.player(session)).await.get().await.status });
        let calls = self.calls(session);
        let mut playing = status == "Playing";
        for call in calls.iter().skip(self.done) {
            playing = match call {
                Call::Play => true,
                Call::Pause => false,
                Call::PlayPause => !playing,
                Call::Next | Call::Previous | Call::Seek(_) | Call::SetPosition(..) => playing,
            };
        }
        self.done = calls.len();
        self.app_plays(session, playing)
    }

    fn received(&mut self, session: &str) -> Result<Vec<MediaAction>, Lacks> {
        Ok(self.calls(session).into_iter().map(action_of).collect())
    }

    fn close(&mut self, session: &str) -> Result<(), Lacks> {
        let released = self.fakes.run(self.fakes.player(session).release_name(session));
        assert!(released.unwrap(), "the player gave up its name");
        Ok(())
    }

    fn unlisted(&self) -> String {
        "org.mpris.MediaPlayer2.absent".to_owned()
    }
}

/// The action a player's call carries out, as `MprisSessions::control` maps them.
fn action_of(call: Call) -> MediaAction {
    let seconds = |micros: i64| f64::from(i32::try_from(micros).unwrap()) / 1_000_000.0;
    match call {
        Call::Play => MediaAction::Play,
        Call::Pause => MediaAction::Pause,
        Call::PlayPause => MediaAction::Toggle,
        Call::Next => MediaAction::Next,
        Call::Previous => MediaAction::Previous,
        Call::Seek(offset) => MediaAction::SeekBy { seconds: seconds(offset) },
        Call::SetPosition(track, position) => {
            assert_eq!(track.as_str(), TRACK, "a seek within the player's own track");
            MediaAction::Seek { seconds: seconds(position) }
        }
    }
}

#[test]
fn sessions_lists_every_session_the_os_lists() {
    let verdict = suite::sessions_lists_every_session_the_os_lists(&mut OnFakePlayers::new());
    assert_eq!(verdict, Verdict::Kept, "the player, as it reports itself");
}

#[test]
fn sessions_leaves_out_a_closed_session() {
    let verdict = suite::sessions_leaves_out_a_closed_session(&mut OnFakePlayers::new());
    assert_eq!(verdict, Verdict::Kept, "a player that gave up its name is not listed");
}

#[test]
fn control_sends_each_action_to_the_session() {
    let verdict = suite::control_sends_each_action_to_the_session(&mut OnFakePlayers::new());
    assert_eq!(verdict, Verdict::Kept, "each action as its MPRIS call, in order");
}

#[test]
fn control_of_a_session_the_os_does_not_list_is_not_found() {
    let mut stage = OnFakePlayers::new();
    let verdict = suite::control_of_a_session_the_os_does_not_list_is_not_found(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "nothing owns the name: NotFound, not Unavailable");
}

#[test]
fn subscribe_calls_the_sink_with_a_change_the_app_makes() {
    let mut stage = OnFakePlayers::new();
    let verdict = suite::subscribe_calls_the_sink_with_a_change_the_app_makes(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "the player's PropertiesChanged, read again");
}

#[test]
fn a_control_is_confirmed_by_the_next_change() {
    let verdict = suite::a_control_is_confirmed_by_the_next_change(&mut OnFakePlayers::new());
    assert_eq!(verdict, Verdict::Kept, "Play, then the player's change to Playing");
}

#[test]
fn dropping_the_subscription_ends_its_calls() {
    let verdict = suite::dropping_the_subscription_ends_its_calls(&mut OnFakePlayers::new());
    assert_eq!(verdict, Verdict::Kept, "the dropped watch takes no item after its drop");
}
