use std::ops::Range;

use eileen_contracts::connectors::AppEvent;
use eileen_contracts::ids::MonoTime;

use super::{IDLE_POLL_NS, MAX_TRACKED, QUIET_NS, RUNNING_POLL_NS, RenderQuery, RenderWatch};
use crate::resolve::bridge::methods::render::{Render, Rendering};
use crate::resolve::bridge::{Code, Failure};

mod random;

const S: u64 = 1_000_000_000;

fn at(seconds: u64) -> MonoTime {
    MonoTime(seconds * S)
}

/// Resolve is at this job, or at one that it does not show.
fn at_work(job: Option<&str>) -> Rendering {
    Rendering { rendering: true, render_job: job.map(str::to_owned) }
}

const NOTHING: Rendering = Rendering { rendering: false, render_job: None };

/// How far `job` is while Resolve is at it.
fn runs(job: &str, pct: f64) -> Render {
    render(job, pct, at_work(Some(job)))
}

fn render(job: &str, pct: f64, at: Rendering) -> Render {
    let file = Some(format!("/tmp/{job}.mov"));
    Render { job: job.to_owned(), file, pct: Some(pct), error: None, took_ms: None, at }
}

/// `job` is done, and Resolve is at something else or at nothing.
fn complete(job: &str, at: Rendering) -> Render {
    Render { took_ms: Some(1_225.0), ..render(job, 100.0, at) }
}

fn refused(code: Code) -> Failure {
    Failure::Refused { code, message: String::new() }
}

fn status(job: &str) -> RenderQuery {
    RenderQuery::Status { render_job: job.to_owned() }
}

fn started(job: &str) -> AppEvent {
    AppEvent::RenderStarted { render_job: job.to_owned() }
}

fn progress(job: &str, pct: u8) -> AppEvent {
    AppEvent::RenderProgress { render_job: job.to_owned(), pct }
}

fn done(job: &str, ok: bool) -> AppEvent {
    AppEvent::RenderDone { render_job: job.to_owned(), ok }
}

/// A watch with the bridge up since second 0 and `job` tracked since then.
fn watching(job: &str) -> RenderWatch {
    let mut watch = RenderWatch::new();
    watch.bridge_up(at(0));
    assert_eq!(watch.started_by_eileen(at(0), job), None);
    watch
}

impl RenderWatch {
    /// Asks what Resolve is at, which is due by now, and takes in the outcome.
    fn search(&mut self, now: MonoTime, outcome: Result<&Rendering, &Failure>) -> Option<AppEvent> {
        assert_eq!(self.ask(now), Some(RenderQuery::IsRendering));
        self.on_is_rendering(now, outcome)
    }

    /// Asks how far `job` is, which is due by now, and takes in the outcome.
    fn look(
        &mut self,
        now: MonoTime,
        job: &str,
        outcome: Result<&Render, &Failure>,
    ) -> Vec<AppEvent> {
        assert_eq!(self.ask(now), Some(status(job)));
        self.on_status(now, job, outcome)
    }
}

#[test]
fn nothing_is_asked_while_the_bridge_is_down() {
    let mut watch = RenderWatch::new();
    assert_eq!((watch.due(), watch.ask(at(100))), (None, None));
    watch.bridge_up(at(10));
    assert_eq!(watch.due(), Some(at(10)), "at once");
    assert_eq!(watch.ask(MonoTime(10 * S - 1)), None, "not before");
    watch.bridge_down();
    assert_eq!((watch.due(), watch.ask(at(11))), (None, None));
}

#[test]
fn a_tracked_render_is_asked_about_while_the_bridge_is_down_and_once_it_is_back() {
    let mut watch = watching("r1");
    watch.bridge_down();
    assert_eq!(watch.look(at(2), "r1", Err(&Failure::BridgeStopped)), [], "to ask starts it");
    assert_eq!(watch.due(), Some(at(4)));
    watch.bridge_up(at(3));
    assert_eq!(watch.ask(at(3)), Some(status("r1")), "at once, and not announced again");
}

#[test]
fn idle_polls_every_five_seconds_and_at_once_on_a_mention() {
    let mut watch = RenderWatch::new();
    watch.bridge_up(at(0));
    for (second, outcome) in [(0, Ok(&NOTHING)), (5, Err(&Failure::TimedOut))] {
        assert_eq!(watch.search(at(second), outcome), None);
        assert_eq!(watch.due(), Some(MonoTime(second * S + IDLE_POLL_NS)));
    }
    watch.mentioned(at(6));
    assert_eq!(watch.ask(at(6)), Some(RenderQuery::IsRendering), "a turn said render");
}

#[test]
fn one_question_is_on_its_way_at_a_time_and_only_its_answer_counts() {
    let mut watch = RenderWatch::new();
    watch.bridge_up(at(0));
    let shown = at_work(Some("r1"));
    assert_eq!(watch.on_is_rendering(at(0), Ok(&shown)), None, "nobody asked");
    assert_eq!(watch.ask(at(0)), Some(RenderQuery::IsRendering));
    watch.mentioned(at(1));
    assert_eq!((watch.due(), watch.ask(at(9))), (None, None), "the answer is still to come");
    assert_eq!(watch.on_status(at(9), "r1", Ok(&runs("r1", 5.0))), [], "to another question");
    assert_eq!(watch.on_is_rendering(at(9), Ok(&shown)), Some(started("r1")));
    assert_eq!(watch.on_is_rendering(at(9), Ok(&at_work(Some("r2")))), None, "it had its answer");
    assert_eq!(watch.due(), Some(at(11)));

    assert_eq!(watch.ask(at(11)), Some(status("r1")));
    assert_eq!(watch.resolve_closed(), [done("r1", false)]);
    assert_eq!(watch.on_status(at(12), "r1", Ok(&render("r1", 5.0, at_work(Some("r2"))))), []);
    assert_eq!(watch.due(), None, "a Resolve that has closed starts no render");
}

#[test]
fn a_render_started_in_resolve_is_announced_once_and_followed_to_the_end() {
    let mut watch = RenderWatch::new();
    watch.bridge_up(at(0));
    assert_eq!(watch.search(at(0), Ok(&at_work(None))), None, "which one is not shown yet");
    assert_eq!(watch.search(at(5), Ok(&at_work(Some("r1")))), Some(started("r1")));
    assert_eq!(watch.due(), Some(MonoTime(5 * S + RUNNING_POLL_NS)));
    assert_eq!(watch.look(at(7), "r1", Ok(&runs("r1", 30.9))), [progress("r1", 30)]);
    assert_eq!(watch.look(at(9), "r1", Ok(&runs("r1", 30.9))), [], "no change");
    let closes_its_file = render("r1", 100.0, at_work(None));
    assert_eq!(watch.look(at(11), "r1", Ok(&closes_its_file)), [progress("r1", 100)]);
    assert_eq!(watch.look(at(13), "r1", Ok(&complete("r1", NOTHING))), [done("r1", true)]);
    assert_eq!(watch.due(), Some(at(18)), "back to idle polling");
}

/// What Resolve is at was read just before the numbers. So one that ended in between goes on for
/// one more look, and is not taken for a new one after its end.
#[test]
fn a_render_that_ends_during_a_look_ends_with_the_next_one() {
    let mut watch = watching("r1");
    let over = complete("r1", at_work(Some("r1")));
    assert_eq!(watch.look(at(2), "r1", Ok(&over)), [progress("r1", 100)]);
    assert_eq!(watch.look(at(4), "r1", Ok(&complete("r1", NOTHING))), [done("r1", true)]);
}

#[test]
fn a_render_started_by_eileen_is_tracked_without_an_announcement() {
    let mut watch = watching("r1");
    watch.mentioned(at(1));
    assert_eq!(watch.due(), Some(at(2)), "a mention does not hurry a tracked render");
    let look = watch.look(at(2), "r1", Ok(&runs("r1", 5.0)));
    assert_eq!(look, [progress("r1", 5)], "the op announced it");
    assert_eq!(watch.started_by_eileen(at(3), "r1"), None, "it is tracked once");
    assert_eq!(
        watch.look(at(4), "r1", Ok(&complete("r1", NOTHING))),
        [progress("r1", 100), done("r1", true)]
    );
    assert_eq!(watch.due(), Some(at(9)));
}

#[test]
fn an_error_ends_a_render_at_once() {
    let mut watch = watching("r1");
    let error = Some("Disco pieno".to_owned());
    let failed = Render { error, ..render("r1", 80.0, NOTHING) };
    assert_eq!(watch.look(at(2), "r1", Ok(&failed)), [progress("r1", 80), done("r1", false)]);
}

/// Between two jobs, a render that goes on looks like one that was stopped.
#[test]
fn a_stopped_render_ends_when_two_looks_in_a_row_show_it() {
    let mut watch = watching("r1");
    let stopped = render("r1", 57.0, NOTHING);
    assert_eq!(watch.look(at(2), "r1", Ok(&stopped)), [progress("r1", 57)], "perhaps a moment");
    let mut second = 4;
    for goes_on in [runs("r1", 57.0), render("r1", 57.0, at_work(None))] {
        assert_eq!(watch.look(at(second), "r1", Ok(&goes_on)), []);
        assert_eq!(watch.look(at(second + 2), "r1", Ok(&stopped)), [], "the first look of these");
        second += 4;
    }
    assert_eq!(watch.look(at(12), "r1", Err(&Failure::TimedOut)), [], "says nothing");
    assert_eq!(watch.look(at(14), "r1", Ok(&stopped)), [done("r1", false)]);
}

/// It was begun once, so it does not wait for a turn that is still to come.
#[test]
fn a_render_that_was_stopped_at_nothing_ends_while_another_goes_on() {
    let mut watch = watching("r1");
    let behind = render("r1", 0.0, at_work(Some("r2")));
    assert_eq!(watch.look(at(2), "r1", Ok(&behind)), [started("r2")]);
    assert_eq!(watch.look(at(4), "r1", Ok(&behind)), [done("r1", false)]);
    assert_eq!(watch.look(at(6), "r2", Ok(&runs("r2", 1.0))), [progress("r2", 1)]);
}

/// A Resolve that shows how long a render has left also shows how long it took. Without that, one
/// at 100 percent was stopped while its file was being closed.
#[test]
fn a_render_at_100_percent_is_done_only_with_the_time_that_it_took() {
    let full = render("r1", 100.0, NOTHING);
    let mut found = RenderWatch::new();
    found.bridge_up(at(0));
    assert_eq!(found.search(at(0), Ok(&at_work(Some("r1")))), Some(started("r1")));
    let mut asked = watching("r1");
    assert_eq!(asked.look(at(2), "r1", Ok(&runs("r1", 99.0))), [progress("r1", 99)]);
    for mut watch in [found, asked] {
        let look = watch.look(at(4), "r1", Ok(&full));
        assert_eq!(look, [progress("r1", 100)], "the time may be about to show");
        assert_eq!(watch.look(at(6), "r1", Ok(&full)), [done("r1", false)]);
    }

    let mut watch = watching("r1");
    let ended = [progress("r1", 100), done("r1", true)];
    assert_eq!(watch.look(at(2), "r1", Ok(&full)), ended, "this Resolve has shown no time yet");
}

/// The user can clear the list or open another project. Nobody saw then how it ended.
#[test]
fn a_render_whose_job_is_gone_ends_when_two_looks_in_a_row_show_it() {
    for (first, then) in [(Code::NoJob, Code::NoJob), (Code::NoProject, Code::NoJob)] {
        let mut watch = watching("r1");
        assert_eq!(watch.look(at(2), "r1", Err(&refused(first))), [], "it may be a moment");
        assert_eq!(watch.look(at(4), "r1", Ok(&runs("r1", 100.0))), [progress("r1", 100)]);
        assert_eq!(watch.look(at(6), "r1", Err(&refused(first))), []);
        // FIXME(#8): it may have been done. `RenderDone` cannot say that nobody knows.
        assert_eq!(watch.look(at(8), "r1", Err(&refused(then))), [done("r1", false)]);
        assert_eq!(watch.due(), Some(at(13)));
    }
}

/// After a moment without a project, the job may be about to be rendered once more.
#[test]
fn signs_of_two_different_ends_are_not_enough_for_one() {
    let mut watch = watching("r1");
    let stopped = render("r1", 0.0, NOTHING);
    for second in [2, 6] {
        let gone = refused(Code::NoProject);
        assert_eq!(watch.look(at(second), "r1", Err(&gone)), []);
        assert_eq!(watch.look(at(second + 2), "r1", Ok(&stopped)), []);
    }
    assert_eq!(watch.look(at(10), "r1", Ok(&stopped)), [done("r1", false)]);
}

/// Looks at `r1` every 30 s, and no look shows a sign of life or an end.
fn stays_quiet(watch: &mut RenderWatch, seconds: Range<u64>, pct: f64, why: Option<&Failure>) {
    let mute = render("r1", pct, at_work(None));
    for second in seconds.step_by(30) {
        assert_eq!(watch.look(at(second), "r1", why.map_or(Ok(&mute), Err)), [], "{second} s");
    }
}

/// Resolve can hang, and after a project was closed during a render it says for good that it
/// renders something. Another percent, or that it is at this one, shows that it goes on.
#[test]
fn a_render_ends_when_nothing_shows_a_sign_of_life_for_ten_minutes() {
    assert_eq!(QUIET_NS, 600 * S);
    for why in [
        None,
        Some(Failure::TimedOut),
        Some(Failure::NotSent),
        Some(refused(Code::NoAnswer)),
        Some(refused(Code::NoTimeline)),
    ] {
        let why = why.as_ref();
        let mut watch = watching("r1");
        assert_eq!(watch.look(at(30), "r1", Ok(&runs("r1", 57.0))), [progress("r1", 57)]);
        stays_quiet(&mut watch, 60..600, 57.0, why);
        let moves = render("r1", 58.0, at_work(None));
        assert_eq!(watch.look(at(600), "r1", Ok(&moves)), [progress("r1", 58)]);
        stays_quiet(&mut watch, 630..1_200, 58.0, why);
        assert_eq!(watch.look(at(1_200), "r1", Ok(&runs("r1", 58.0))), [], "Resolve is at it");
        stays_quiet(&mut watch, 1_230..1_800, 58.0, why);
        let mute = render("r1", 58.0, at_work(None));
        let last = watch.look(at(1_800), "r1", why.map_or(Ok(&mute), Err));
        assert_eq!(last, [done("r1", false)]);
        let still = at_work(Some("r1"));
        assert_eq!(watch.search(at(1_805), Ok(&still)), Some(started("r1")), "it was not over");
    }
}

#[test]
fn a_render_that_the_last_quiet_look_shows_as_done_is_done() {
    let mut watch = watching("r1");
    assert_eq!(watch.look(at(30), "r1", Ok(&runs("r1", 100.0))), [progress("r1", 100)]);
    stays_quiet(&mut watch, 60..630, 100.0, Some(&Failure::TimedOut));
    assert_eq!(watch.look(at(630), "r1", Ok(&complete("r1", NOTHING))), [done("r1", true)]);
}

/// An index that goes to the start of a long file can mean that Resolve writes it a second time.
#[test]
fn a_render_goes_on_while_its_file_is_being_closed_however_long_that_takes() {
    let mut watch = watching("r1");
    let mut without_times = watch.clone();
    assert_eq!(watch.look(at(30), "r1", Ok(&runs("r1", 99.0))), [progress("r1", 99)]);
    let closes_its_file = render("r1", 100.0, at_work(None));
    assert_eq!(watch.look(at(60), "r1", Ok(&closes_its_file)), [progress("r1", 100)]);
    stays_quiet(&mut watch, 90..7_200, 100.0, None);
    assert_eq!(watch.look(at(7_200), "r1", Ok(&complete("r1", NOTHING))), [done("r1", true)]);

    // Where no time has shown, Resolve may be at another one by now.
    assert_eq!(without_times.look(at(60), "r1", Ok(&closes_its_file)), [progress("r1", 100)]);
    stays_quiet(&mut without_times, 90..660, 100.0, None);
    assert_eq!(without_times.look(at(660), "r1", Ok(&closes_its_file)), [done("r1", false)]);
}

/// The clock can run on while the computer sleeps. However long that is, it counts as a minute.
#[test]
fn sleep_does_not_end_a_render() {
    let mut watch = watching("r1");
    assert_eq!(watch.look(at(2), "r1", Ok(&runs("r1", 40.0))), [progress("r1", 40)]);
    assert_eq!(watch.ask(at(4)), Some(status("r1")));
    let night = 28_800;
    assert_eq!(watch.on_status(at(night), "r1", Err(&Failure::TimedOut)), []);
    let mut hung = watch.clone();
    assert_eq!(watch.look(at(night + 2), "r1", Ok(&runs("r1", 41.0))), [progress("r1", 41)]);

    stays_quiet(&mut hung, night + 30..night + 540, 40.0, Some(&Failure::TimedOut));
    let last = hung.look(at(night + 540), "r1", Err(&Failure::TimedOut));
    assert_eq!(last, [done("r1", false)]);
}

#[test]
fn a_render_ends_with_the_resolve_that_made_it() {
    let mut watch = watching("r1");
    assert_eq!(watch.look(at(2), "r1", Ok(&runs("r1", 100.0))), [progress("r1", 100)]);
    watch.started_by_eileen(at(3), "r2");
    // FIXME(#8): the first may be done. `RenderDone` cannot say that nobody knows.
    assert_eq!(watch.resolve_closed(), [done("r1", false), done("r2", false)]);
    assert_eq!(watch.due(), None, "the bridge is down with it");
    assert_eq!(watch.resolve_closed(), []);
}

/// The next one of a queue shows while the end of the one before it was not seen yet.
#[test]
fn renders_that_follow_each_other_each_have_their_own_end() {
    let mut watch = watching("r1");
    let ended = [progress("r1", 100), done("r1", true), started("r2")];
    assert_eq!(watch.look(at(2), "r1", Ok(&complete("r1", at_work(Some("r2"))))), ended);
    let stopped = render("r2", 57.0, at_work(Some("r3")));
    assert_eq!(watch.look(at(4), "r2", Ok(&stopped)), [progress("r2", 57), started("r3")]);
    assert_eq!(watch.look(at(6), "r2", Err(&Failure::TimedOut)), []);
    assert_eq!(watch.look(at(8), "r3", Ok(&runs("r3", 5.0))), [progress("r3", 5)], "in turn");
    assert_eq!(watch.look(at(10), "r2", Ok(&stopped)), [done("r2", false)]);
    assert_eq!(watch.ask(at(12)), Some(status("r3")));
}

#[test]
fn only_so_many_renders_are_tracked() {
    assert_eq!(MAX_TRACKED, 4);
    let mut watch = watching("r0");
    for job in ["r1", "r2"] {
        assert_eq!(watch.started_by_eileen(at(0), job), None);
    }
    let behind = |job, next| render(job, 0.0, at_work(Some(next)));
    assert_eq!(watch.look(at(2), "r0", Ok(&behind("r0", "r3"))), [started("r3")]);
    assert_eq!(watch.look(at(4), "r1", Ok(&behind("r1", "r4"))), [], "it can be found later");
    assert_eq!(watch.ask(at(6)), Some(status("r2")));
    let ends = watch.started_by_eileen(at(7), "mine");
    assert_eq!(ends, Some(done("r2", false)), "it was not looked at for longest");
    assert_eq!(watch.on_status(at(8), "r2", Ok(&runs("r2", 1.0))), [], "it is not tracked now");
    assert_eq!(watch.ask(at(10)), Some(status("r0")));
}

#[test]
fn an_id_that_can_be_none_is_ignored() {
    let mut watch = RenderWatch::new();
    watch.bridge_up(at(0));
    for (second, id) in ["", "job 1", "caf\u{e9}", &"x".repeat(65)].into_iter().enumerate() {
        let now = at(5 * second as u64);
        assert_eq!(watch.started_by_eileen(now, id), None);
        assert_eq!(watch.search(now, Ok(&at_work(Some(id)))), None, "{id:?}");
    }
    let old = Rendering { rendering: false, render_job: Some("r9".to_owned()) };
    assert_eq!(watch.search(at(20), Ok(&old)), None, "nothing renders");
    assert_eq!(watch.started_by_eileen(at(20), &"x".repeat(64)), None);
    assert_eq!(watch.ask(at(22)), Some(status(&"x".repeat(64))));
}

#[test]
fn the_end_of_time_is_no_trap() {
    let mut watch = watching("r1");
    assert_eq!(watch.look(MonoTime(u64::MAX), "r1", Err(&Failure::TimedOut)), []);
    assert_eq!(watch.due(), Some(MonoTime(u64::MAX)), "saturating, never wrapping");
}
