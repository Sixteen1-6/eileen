//! The conformance suites (`tests/conformance/`, docs/LINUX.md section 6) on `eileen-platform`'s
//! fakes, the reference WP0 keeps beside each trait: `MediaSessions` on `FakeMediaSessions` here,
//! `Apps` on `FakeApps` (`apps`) and `RecentSources` on `FakeRecentSources` (`recent_sources`).
//! `mpris::conformance`, `apps::conformance` and `recent_sources::conformance` run them on the Linux
//! backends over fakes, and the session tests against the desktop lane's real services. A case the
//! fake breaks or cannot run is a finding for WP0, never a case bent to pass: its test asserts the
//! verdict, with a `FIXME` naming the finding in docs/wp/WP10-linux.md and the doc the rule comes
//! from where the fake breaks it.

use eileen_contracts::desktop::MediaState;
use eileen_contracts::ids::Untrusted;
use eileen_contracts::tools::apps::MediaAction;
use eileen_platform::FakeMediaSessions;

use suite::{MediaStage, Shown};
use verdict::{Lacks, Verdict};

#[path = "../conformance/verdict.rs"]
#[expect(unreachable_pub, reason = "the suites' items are public in eileen-platform, their home")]
pub(crate) mod verdict;

#[path = "../conformance/media_sessions.rs"]
#[expect(unreachable_pub, reason = "the suites' items are public in eileen-platform, their home")]
pub(crate) mod suite;

#[path = "../conformance/apps.rs"]
#[expect(unreachable_pub, reason = "the suites' items are public in eileen-platform, their home")]
pub(crate) mod apps_suite;

#[path = "../conformance/recent_sources.rs"]
#[expect(unreachable_pub, reason = "the suites' items are public in eileen-platform, their home")]
pub(crate) mod recent_suite;

mod apps;
mod recent_sources;

/// Asserts that a case the fake breaks broke at its rule's own step: its verdict is `Broken` with
/// the text that step gives, which starts with `rule`, so a break at an earlier step fails the
/// test.
fn broken_at(verdict: &Verdict, rule: &str) {
    assert!(
        matches!(verdict, Verdict::Broken(seen) if seen.starts_with(rule)),
        "the fake breaks this rule, at its own step, until WP0 changes it: {verdict:?}"
    );
}

/// The one session the fake's stage opens.
const SESSION: &str = "fake-player";

/// `FakeMediaSessions`, with the sessions its apps show and how many of the controls sent the
/// apps have done.
#[derive(Debug, Default)]
struct OnTheFake {
    media: FakeMediaSessions,
    shown: Vec<MediaState>,
    done: usize,
}

impl OnTheFake {
    /// Sets the fake's sessions to what the apps show, which tells its subscribers.
    fn show(&mut self, session: &str, playing: bool) {
        for state in self.shown.iter_mut().filter(|state| state.session == session) {
            state.playing = playing;
        }
        self.media.set_sessions(self.shown.clone());
    }
}

impl MediaStage for OnTheFake {
    type Media = FakeMediaSessions;

    fn media(&self) -> &FakeMediaSessions {
        &self.media
    }

    fn open(&mut self) -> Result<Shown, Lacks> {
        self.shown.push(MediaState {
            session: SESSION.to_owned(),
            app: "Fake Player".to_owned(),
            title: Untrusted::new("Song One".to_owned()),
            artist: Some(Untrusted::new("Ada".to_owned())),
            position_s: Some(0.0),
            duration_s: Some(240.0),
            playing: false,
        });
        self.media.set_sessions(self.shown.clone());
        Ok(Shown {
            session: SESSION.to_owned(),
            app: "Fake Player".to_owned(),
            title: "Song One".to_owned(),
            playing: false,
        })
    }

    fn app_plays(&mut self, session: &str, playing: bool) -> Result<(), Lacks> {
        self.show(session, playing);
        Ok(())
    }

    fn app_obeys(&mut self, session: &str) -> Result<(), Lacks> {
        let controls = self.media.controls();
        let mut playing = self.shown.iter().any(|state| state.session == session && state.playing);
        for (_, action) in controls.iter().skip(self.done).filter(|(to, _)| to == session) {
            playing = match action {
                MediaAction::Play => true,
                MediaAction::Pause => false,
                MediaAction::Toggle => !playing,
                MediaAction::Status
                | MediaAction::Next
                | MediaAction::Previous
                | MediaAction::Seek { .. }
                | MediaAction::SeekBy { .. } => playing,
            };
        }
        self.done = controls.len();
        self.show(session, playing);
        Ok(())
    }

    fn received(&mut self, session: &str) -> Result<Vec<MediaAction>, Lacks> {
        let controls = self.media.controls().into_iter();
        Ok(controls.filter(|(to, _)| to == session).map(|(_, action)| action).collect())
    }

    fn close(&mut self, session: &str) -> Result<(), Lacks> {
        self.shown.retain(|state| state.session != session);
        self.media.set_sessions(self.shown.clone());
        Ok(())
    }

    fn unlisted(&self) -> String {
        "absent-player".to_owned()
    }
}

#[test]
fn the_verdict_module_is_the_shell_crates_copy() {
    assert_eq!(
        include_str!("../conformance/verdict.rs"),
        include_str!("../../../eileen-shell-linux/tests/conformance/verdict.rs"),
        "the two crates' suites share one verdict module, which moves to eileen-platform with them"
    );
}

#[test]
fn sessions_lists_every_session_the_os_lists() {
    let verdict = suite::sessions_lists_every_session_the_os_lists(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the fake lists what it was set");
}

#[test]
fn sessions_leaves_out_a_closed_session() {
    let verdict = suite::sessions_leaves_out_a_closed_session(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the fake lists what it was set last");
}

#[test]
fn control_sends_each_action_to_the_session() {
    let verdict = suite::control_sends_each_action_to_the_session(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the fake records each control");
}

#[test]
fn control_of_a_session_the_os_does_not_list_is_not_found() {
    let verdict =
        suite::control_of_a_session_the_os_does_not_list_is_not_found(&mut OnTheFake::default());
    // FIXME(CS1): FakeMediaSessions records a control of a session it does not list and answers
    // Ok, where the action reached nothing. The rule is `PlatformError::NotFound`'s doc, which
    // `MediaSessions::control`'s doc does not repeat yet (docs/wp/WP10-linux.md, Findings for
    // other packages).
    assert!(
        matches!(verdict, Verdict::Broken(_)),
        "the fake breaks this rule until WP0 changes it: {verdict:?}"
    );
}

#[test]
fn subscribe_calls_the_sink_with_a_change_the_app_makes() {
    let verdict =
        suite::subscribe_calls_the_sink_with_a_change_the_app_makes(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the fake tells its subscribers each session it is set");
}

#[test]
fn a_control_is_confirmed_by_the_next_change() {
    let verdict = suite::a_control_is_confirmed_by_the_next_change(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the stage's app does what the fake recorded");
}

#[test]
fn dropping_the_subscription_ends_its_calls() {
    let verdict = suite::dropping_the_subscription_ends_its_calls(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the fake forgets a sink whose subscription dropped");
}
