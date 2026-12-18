//! The conformance suite of `AudioEndpoints` (BUILD.md section 3.4; docs/LINUX.md section 6): one
//! case per rule of the trait's docs, of `ThreadTicket`'s, `EndpointInfo`'s, `AudioFacts`' and
//! `Subscription`'s, and of `PlatformError`'s where they say which error a case expects, each named
//! after its rule and citing its source, generic over the trait and run on an [`AudioStage`], the
//! place it runs in. It names no type of any one OS and takes and gives plain data, so it moves to
//! `eileen-platform` unchanged, for every implementation to run.
//!
//! Only rules that hold on every OS are here. The trait's docs speak of Windows (MMCSS, its
//! communications ducking, `IMMNotificationClient`), so where an OS has no such thing a case takes
//! each answer `PlatformError`'s docs allow it: opting back into ducking is `Ok` or `Unavailable`,
//! "Not on this OS". An endpoint method that finds no endpoint (`NotFound`, as on a machine with
//! no microphone) leaves its case unchecked, since there is no mix format to check.
//!
//! A case ends at the first step that breaks its rule or that its stage lacks, or at a call to a
//! method that the stage says its implementation does not serve yet, when that call answers
//! `Unavailable`. It waits only for what it or its stage caused, with no timer of its own: a
//! change that never reaches a sink holds it until the test harness's timeout. A sink's calls
//! carry no payload, so a watch case sets aside the calls that arrived before the step it judges
//! (the change, or the drop of a subscription), as an implementation that calls a sink when it
//! subscribes does, and counts only those after it.

use std::sync::mpsc::{Receiver, sync_channel};

use eileen_platform::{AudioEndpoints, PlatformError, StreamCategory, Subscription, ThreadTicket};

use super::verdict::{Lacks, Verdict, check, failed, verdict};

/// What the OS holds of the audio threads the implementation registered, as a stage sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Held {
    /// How many threads of the process the OS holds as audio threads now.
    pub threads: u32,
    /// Whether the thread that asks is one of them, or `None` from a stage that sees only how
    /// many there are.
    pub this_thread: Option<bool>,
}

/// Where a case runs: the implementation, and the OS around it, whose audio threads the stage
/// reads and whose endpoints it changes as their user would.
pub trait AudioStage {
    /// The implementation under test.
    type Endpoints: AudioEndpoints;

    /// The implementation.
    fn endpoints(&self) -> &Self::Endpoints;

    /// What the OS holds now, read on the calling thread, which may be any thread of the
    /// process: a case registers from two.
    fn held(&self) -> Result<Held, Lacks>;

    /// An endpoint arrives, leaves or becomes the default, as when the user plugs a headset in.
    fn endpoint_changes(&mut self) -> Result<(), Lacks>;

    /// Why the implementation does not serve `method`, named as the trait names it, yet: it then
    /// answers `Unavailable`, and a case that calls it is unchecked from there. `None` when it
    /// serves it.
    fn unserved(&self, method: &str) -> Option<Lacks>;
}

/// Both capture categories, each with its own default endpoint.
const CATEGORIES: [StreamCategory; 2] = [StreamCategory::Communications, StreamCategory::Speech];

/// What the OS lacks where an endpoint method answers `NotFound`.
const NO_ENDPOINT: &str = "an endpoint: the OS answered NotFound, as a machine with none does";

/// How many calls a sink's channel holds; a full one drops the next, and no case causes that many.
const SINK_BOUND: usize = 16;

/// `register_audio_thread`: "Registers the calling thread", which its ticket says it did. While
/// the ticket lives, the OS holds one thread more, the calling one.
pub fn a_registration_holds_the_calling_thread<S: AudioStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let before = stage.held()?;
        let _ticket = registered(stage)?;
        holds(stage.held()?, before.threads.saturating_add(1), true, "once registered")
    })
}

/// `register_audio_thread`: "the ticket reverts it on drop"; `ThreadTicket`: "dropping it reverts
/// the thread". Once the ticket drops, the OS holds the threads it held before, and not this one.
pub fn dropping_the_ticket_reverts_the_thread<S: AudioStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let before = stage.held()?;
        let ticket = registered(stage)?;
        holds(stage.held()?, before.threads.saturating_add(1), true, "once registered")?;
        drop(ticket);
        holds(stage.held()?, before.threads, false, "once its ticket dropped")
    })
}

/// `ThreadTicket`: reverted "on the thread that joined it", and not `Send` on any OS, so each
/// thread holds its own. Two threads register; the second's ticket, dropped on its own thread,
/// reverts that thread alone, and the first stays held until its own ticket drops.
pub fn each_ticket_reverts_its_own_thread<S: AudioStage + Sync>(stage: &mut S) -> Verdict {
    verdict(|| {
        let stage = &*stage;
        let before = stage.held()?.threads;
        let first = registered(stage)?;
        let second = std::thread::scope(|scope| {
            let other = scope.spawn(|| {
                let ticket = registered(stage)?;
                holds(stage.held()?, before.saturating_add(2), true, "both registered")?;
                drop(ticket);
                holds(stage.held()?, before.saturating_add(1), false, "the second's ticket dropped")
            });
            other.join()
        });
        let panicked = || Verdict::Broken("the second thread panicked".to_owned());
        second.unwrap_or_else(|_panic| Err(panicked()))?;
        let after = stage.held()?;
        holds(after, before.saturating_add(1), true, "the first, once the second's dropped")?;
        drop(first);
        holds(stage.held()?, before, false, "the first's ticket dropped")
    })
}

/// `set_communications_ducking`: "Opts the session out of" ducking, as BUILD.md section 2.8's
/// audio row has it for the Communications category ("with Windows ducking of other apps opted
/// out"). An OS with no ducking has nothing to opt out of and ducks nothing, so the opt-out
/// answers `Ok` on every OS.
pub fn opting_out_of_ducking_answers_ok<S: AudioStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let answer = stage.endpoints().set_communications_ducking(true);
        let unserved = stage.unserved("set_communications_ducking");
        served(answer, "set_communications_ducking(true)", unserved)
    })
}

/// `set_communications_ducking`: "(or back into)" ducking; `PlatformError::Unavailable`: "Not on
/// this OS". Opting back in answers `Ok`, or `Unavailable` on an OS with no ducking of its own to
/// opt into, and nothing else.
pub fn opting_back_into_ducking_answers_ok_or_unavailable<S: AudioStage>(stage: &mut S) -> Verdict {
    verdict(|| match stage.endpoints().set_communications_ducking(false) {
        Ok(()) | Err(PlatformError::Unavailable { .. }) => Ok(()),
        Err(error) => Err(failed("set_communications_ducking(false)")(error)),
    })
}

/// `default_capture`: "The default capture endpoint for `category`"; `EndpointInfo`: "Its mix
/// format's sample rate, Hz" and "channel count". For each category, an endpoint with a mix
/// format: a rate above 0 Hz and at least one channel.
pub fn default_capture_gives_an_endpoint_with_a_mix_format<S: AudioStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        for category in CATEGORIES {
            let answer = stage.endpoints().default_capture(category);
            let info = found(answer, "default_capture", stage.unserved("default_capture"))?;
            let (rate, channels) = (info.sample_rate_hz, info.channels);
            check(rate > 0 && channels > 0, || {
                format!("{category:?}'s endpoint mixes at {rate} Hz with {channels} channels")
            })?;
        }
        Ok(())
    })
}

/// `default_render_loopback`: "The default render endpoint's loopback, the far-end reference for
/// echo cancellation"; `EndpointInfo`'s mix format, as for capture. An endpoint with a mix format.
pub fn default_render_loopback_gives_an_endpoint_with_a_mix_format<S: AudioStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        let answer = stage.endpoints().default_render_loopback();
        let unserved = stage.unserved("default_render_loopback");
        let info = found(answer, "default_render_loopback", unserved)?;
        let (rate, channels) = (info.sample_rate_hz, info.channels);
        check(rate > 0 && channels > 0, || {
            format!("the loopback mixes at {rate} Hz with {channels} channels")
        })
    })
}

/// `endpoints`: "The endpoints for the machine profile's facts"; `AudioFacts`: the default capture
/// and render endpoints are each "an index into" their list, and `EndpointFacts` gives each its mix
/// format. Each default names an endpoint listed, and each endpoint has a mix format.
pub fn endpoints_lists_its_defaults_and_their_mix_formats<S: AudioStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let facts = found(stage.endpoints().endpoints(), "endpoints", stage.unserved("endpoints"))?;
        let capture = facts.default_capture.map(usize::from);
        check(capture.is_none_or(|at| at < facts.capture.len()), || {
            format!("the default capture {capture:?} among {} listed", facts.capture.len())
        })?;
        let render = facts.default_render.map(usize::from);
        check(render.is_none_or(|at| at < facts.render.len()), || {
            format!("the default render {render:?} among {} listed", facts.render.len())
        })?;
        let listed = facts.capture.iter().chain(&facts.render);
        let bad = listed.filter(|endpoint| endpoint.mix_hz == 0 || endpoint.channels == 0).count();
        check(bad == 0, || format!("{bad} listed endpoints have no mix format"))
    })
}

/// `watch_endpoints`: "Calls `sink` when an endpoint arrives, leaves or becomes the default". A
/// change the stage makes reaches the sink after it.
pub fn watch_endpoints_calls_the_sink_on_a_change<S: AudioStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let (_subscription, calls) = watched(stage)?;
        let _early = calls.try_iter().count();
        stage.endpoint_changes()?;
        called(&calls)
    })
}

/// `Subscription`: "dropping it unsubscribes". A change made after the drop reaches a sink still
/// subscribed, and the one whose subscription dropped has not been called since the drop.
pub fn dropping_the_subscription_ends_its_calls<S: AudioStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let (dropped, gone) = watched(stage)?;
        let (_kept, calls) = watched(stage)?;
        let _early = (gone.try_iter().count(), calls.try_iter().count());
        drop(dropped);
        stage.endpoint_changes()?;
        called(&calls)?;
        let late = gone.try_iter().count();
        check(late == 0, || format!("the dropped subscription's sink was called {late} times"))
    })
}

/// A ticket for the calling thread, unchecked where the stage says the implementation does not
/// register threads yet and it answers `Unavailable`.
fn registered<S: AudioStage>(stage: &S) -> Result<ThreadTicket, Verdict> {
    let answer = stage.endpoints().register_audio_thread();
    served(answer, "register_audio_thread", stage.unserved("register_audio_thread"))
}

/// A step that holds when the OS holds `threads` threads and, where the stage can tell, holds the
/// calling thread or not as `this_thread` says.
fn holds(held: Held, threads: u32, this_thread: bool, when: &str) -> Result<(), Verdict> {
    let kept = held.threads == threads && held.this_thread != Some(!this_thread);
    check(kept, || {
        let this = if this_thread { "this one among them" } else { "not this one" };
        format!("{when}, the OS held {held:?}, where it should hold {threads} threads, {this}")
    })
}

/// A subscription to the implementation's endpoint changes, and where its sink reports each call.
fn watched<S: AudioStage>(stage: &S) -> Result<(Subscription, Receiver<()>), Verdict> {
    let (sender, calls) = sync_channel(SINK_BOUND);
    let sink = Box::new(move || {
        // A full channel drops the call: no case causes that many.
        let _ignored = sender.try_send(());
    });
    let answer = stage.endpoints().watch_endpoints(sink);
    let subscription = served(answer, "watch_endpoints", stage.unserved("watch_endpoints"))?;
    Ok((subscription, calls))
}

/// Waits for the sink behind `calls` to be called.
fn called(calls: &Receiver<()>) -> Result<(), Verdict> {
    calls.recv().map_err(|_dropped| {
        Verdict::Broken("the sink was dropped before an endpoint change reached it".to_owned())
    })
}

/// What a call's answer means where the implementation may not serve the method yet: when the
/// stage says so (`unserved`) and the answer is `Unavailable`, the case is unchecked from there,
/// naming why; any other error breaks the rule.
fn served<T>(
    answer: Result<T, PlatformError>,
    call: &'static str,
    unserved: Option<Lacks>,
) -> Result<T, Verdict> {
    answer.map_err(|error| match (unserved, &error) {
        (Some(lacks), PlatformError::Unavailable { .. }) => lacks.into(),
        _ => failed(call)(error),
    })
}

/// What an endpoint method's answer means: as [`served`], and `NotFound`, what "never existed"
/// (`PlatformError::NotFound`), as on a machine with no such endpoint, leaves the case unchecked,
/// with no endpoint to check.
fn found<T>(
    answer: Result<T, PlatformError>,
    call: &'static str,
    unserved: Option<Lacks>,
) -> Result<T, Verdict> {
    match answer {
        Err(PlatformError::NotFound { .. }) => Err(Lacks(NO_ENDPOINT).into()),
        answer => served(answer, call, unserved),
    }
}
