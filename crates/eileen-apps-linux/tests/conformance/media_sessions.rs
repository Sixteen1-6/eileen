//! The conformance suite of `MediaSessions` (BUILD.md section 3.4; docs/LINUX.md section 6): one
//! case per rule of the trait's docs, of `PlatformError`'s docs where they say which error a case
//! expects, and of section 2.7's media control, each named after its rule and citing its source,
//! generic over the trait and run on a [`MediaStage`], the place it runs in. It names no type of
//! any one OS and takes and gives plain data, so it moves to `eileen-platform` unchanged, for every
//! implementation to run.
//!
//! A case ends at the first step that breaks its rule or that its stage lacks. It waits only for
//! what it or its stage caused, with no timer of its own: a state that never reaches a sink holds
//! it until the test harness's timeout.

use std::sync::mpsc::{Receiver, sync_channel};

use eileen_contracts::desktop::MediaState;
use eileen_contracts::tools::apps::MediaAction;
use eileen_platform::{MediaSessions, PlatformError, Subscription};

use super::verdict::{Lacks, Verdict, check, failed, verdict};

/// What a session shows: as the stage's app set it, or as the stage read it from the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// Its id, as the OS names it.
    pub session: String,
    /// The app that owns it.
    pub app: String,
    /// What is playing.
    pub title: String,
    /// Whether it is playing.
    pub playing: bool,
}

/// Where a case runs: the implementation, and the apps around it, which the stage drives as their
/// user and the OS would.
pub trait MediaStage {
    /// The implementation under test.
    type Media: MediaSessions;

    /// The implementation.
    fn media(&self) -> &Self::Media;

    /// An app opens a session; answers what it shows. A stage that reports what its app receives
    /// gives it an app that can do every action.
    fn open(&mut self) -> Result<Shown, Lacks>;

    /// The app of `session` plays, or pauses, by itself, as when its user presses its own button.
    fn app_plays(&mut self, session: &str, playing: bool) -> Result<(), Lacks>;

    /// The app of `session` does what each play, pause and toggle sent to it since the last call
    /// asks, as a player does on its own.
    fn app_obeys(&mut self, session: &str) -> Result<(), Lacks>;

    /// Every action the app of `session` has received, in order.
    fn received(&mut self, session: &str) -> Result<Vec<MediaAction>, Lacks>;

    /// The app closes `session`, as a player that quits.
    fn close(&mut self, session: &str) -> Result<(), Lacks>;

    /// A session id that the OS does not list.
    fn unlisted(&self) -> String;
}

/// The actions that ask an app to do something, which it receives: every one but `Status`, which
/// reads. The seek stays within any track a stage plays.
const ACTIONS: [MediaAction; 7] = [
    MediaAction::Play,
    MediaAction::Pause,
    MediaAction::Toggle,
    MediaAction::Next,
    MediaAction::Previous,
    MediaAction::SeekBy { seconds: -5.0 },
    MediaAction::Seek { seconds: 30.0 },
];

/// How many states a case's sink keeps unread, at most: far more than any case causes.
const SINK_BOUND: usize = 64;

/// `sessions`: "Every session the OS lists." A session an app opened is listed, as it shows.
pub fn sessions_lists_every_session_the_os_lists<S: MediaStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let shown = stage.open()?;
        let listed = stage.media().sessions().map_err(failed("sessions"))?;
        let found = listed.iter().find(|state| state.session == shown.session);
        check(found.is_some_and(|state| shows(state, &shown)), || {
            format!("{shown:?} is not among the sessions listed: {listed:?}")
        })
    })
}

/// `sessions`, the other way round: a session its app has closed, which the OS no longer lists,
/// is not listed.
pub fn sessions_leaves_out_a_closed_session<S: MediaStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let shown = stage.open()?;
        stage.close(&shown.session)?;
        let listed = stage.media().sessions().map_err(failed("sessions"))?;
        check(listed.iter().all(|state| state.session != shown.session), || {
            format!("{} is listed after its app closed it: {listed:?}", shown.session)
        })
    })
}

/// `control`: "Sends `action` to `session`." Each action that asks the app to do something reaches
/// it, in the order sent. A stage that cannot report what its app received ends the case before
/// anything is sent, so a real app is never asked for what it may not do.
pub fn control_sends_each_action_to_the_session<S: MediaStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let shown = stage.open()?;
        let before = stage.received(&shown.session)?.len();
        for action in ACTIONS {
            stage.media().control(&shown.session, &action).map_err(failed("control"))?;
        }
        let received = stage.received(&shown.session)?;
        let sent = received.get(before..).unwrap_or_default();
        check(sent == ACTIONS, || format!("the app received {sent:?}, not {ACTIONS:?}"))
    })
}

/// `control` of a session the OS does not list sends the action nowhere, so it fails as
/// `PlatformError::NotFound`. The rule's source is that variant's doc, "the window, element, app or
/// file is gone or never existed": `MediaSessions::control`'s own doc, "Sends `action` to
/// `session`", says nothing of it until WP0 adds it (finding CS1 in docs/wp/WP10-linux.md), and
/// until then `FakeMediaSessions` answers `Ok` and breaks this case.
pub fn control_of_a_session_the_os_does_not_list_is_not_found<S: MediaStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        let answer = stage.media().control(&stage.unlisted(), &MediaAction::Pause);
        check(matches!(answer, Err(PlatformError::NotFound { .. })), || {
            format!("a control of a session nobody lists answered {answer:?}")
        })
    })
}

/// `subscribe`: "Calls `sink` with every change." A change the app makes by itself reaches the
/// sink.
pub fn subscribe_calls_the_sink_with_a_change_the_app_makes<S: MediaStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        let shown = stage.open()?;
        let (_subscription, states) = subscribed(stage)?;
        stage.app_plays(&shown.session, !shown.playing)?;
        awaited(&states, &shown.session, !shown.playing)
    })
}

/// Section 2.7: an action is "confirmed by the next event". Once the app has done what `control`
/// sent it, the sink's next state of the session shows it done.
pub fn a_control_is_confirmed_by_the_next_change<S: MediaStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let shown = stage.open()?;
        let (_subscription, states) = subscribed(stage)?;
        let action = if shown.playing { MediaAction::Pause } else { MediaAction::Play };
        stage.media().control(&shown.session, &action).map_err(failed("control"))?;
        stage.app_obeys(&shown.session)?;
        awaited(&states, &shown.session, !shown.playing)
    })
}

/// `Subscription`: "dropping it unsubscribes". A change made after the drop reaches a subscriber
/// still there, and the one that dropped has had no state that shows it.
pub fn dropping_the_subscription_ends_its_calls<S: MediaStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let shown = stage.open()?;
        let (dropped, gone) = subscribed(stage)?;
        let (_kept, states) = subscribed(stage)?;
        drop(dropped);
        stage.app_plays(&shown.session, !shown.playing)?;
        awaited(&states, &shown.session, !shown.playing)?;
        // Every state the dropped sink took after the drop would show the change, and a state of
        // the session from before it does not.
        let late: Vec<MediaState> = gone
            .try_iter()
            .filter(|state| state.session == shown.session && state.playing != shown.playing)
            .collect();
        check(late.is_empty(), || format!("the dropped subscription's sink still took {late:?}"))
    })
}

/// Whether `state` shows what `shown` says.
fn shows(state: &MediaState, shown: &Shown) -> bool {
    state.app == shown.app && *state.title.get() == shown.title && state.playing == shown.playing
}

/// A subscription to the stage's sessions, and where its sink sends each state.
fn subscribed<S: MediaStage>(stage: &S) -> Result<(Subscription, Receiver<MediaState>), Verdict> {
    let (sender, states) = sync_channel(SINK_BOUND);
    let sink = Box::new(move |state| {
        // A full channel drops the state: no case causes that many.
        let _ignored = sender.try_send(state);
    });
    let subscription = stage.media().subscribe(sink).map_err(failed("subscribe"))?;
    Ok((subscription, states))
}

/// Waits for a state of `session` that shows `playing`, passing over the others.
fn awaited(states: &Receiver<MediaState>, session: &str, playing: bool) -> Result<(), Verdict> {
    loop {
        let Ok(state) = states.recv() else {
            let seen = format!("the sink was dropped before {session} showed playing {playing}");
            return Err(Verdict::Broken(seen));
        };
        if state.session == session && state.playing == playing {
            return Ok(());
        }
    }
}
