//! Jobs whose calls to the model would cost extra, through `Core::step` (BUILD.md section 2.3, "When
//! answers begin to cost extra"): one that runs is interrupted, none starts, and with the user's yes
//! or the reset each goes on.

use eileen_contracts::bus::{BusEvent, QueueReason};
use eileen_contracts::core_io::{ActivityEvent, Effect, Input, PlaybackEvent, UserInput};
use eileen_contracts::harness::{
    BrainEvent, FailedCall, JobBinding, ServiceProblem, WorkerCmd, WorkerEvent,
};
use eileen_contracts::ids::{JobId, Untrusted, WallTime, WorkerSessionId};
use eileen_contracts::jobs::{Cost, JobStatus};
use eileen_contracts::speech::VoiceEvent;
use serde_json::json;

use super::credits::{
    MINUTE_US, RESET, answered, at_the_pause, click, on_credits, open, paid, row as asks,
};
use super::fan_out::launch;
use super::jobs::{BRAIN, addressed, dispatch_from, finished, init, tool_reply, worker_ready};
use super::no_answer::looked_up_unasked;
use super::no_speaker::lose;
use super::screen::{at_a_pause, hint};
use super::steering::{
    accepted_all, announcements, commands, control, job_args, replies, row, start, starts,
};
use super::{Harness, ask_brain, brain_turn, delta, done, events, spoken};
use crate::TimerKind;

const GO_ON: &str = "You were stopped because the user's plan had reached its limit, not for \
                     anything you did. Go on with the task from where you stopped.";

/// The end of a turn that was interrupted.
pub(super) fn interrupted() -> WorkerEvent {
    let summary = Untrusted::new(String::new());
    WorkerEvent::TurnDone { cost: Cost::default(), is_error: true, summary }
}

/// A session hears that credits pay for its calls, from a limit of all models or of its own alone.
pub(super) fn paid_in(session: WorkerSessionId, model_only: bool) -> Input {
    Input::Worker(session, WorkerEvent::RateLimit(on_credits(model_only, RESET)))
}

/// A job called "the report" at work, and its session.
pub(super) fn report(h: &mut Harness) -> (JobId, WorkerSessionId) {
    let (job, session) = start(h, "general", "the report");
    h.step(Input::Worker(session, worker_ready()));
    h.step(Input::Worker(session, init()));
    (job, session)
}

/// The same, stopped since credits pay in the place of a limit of all models.
fn stopped(h: &mut Harness) -> (JobId, WorkerSessionId) {
    let (job, session) = report(h);
    let effects = h.step(paid_in(session, false));
    assert_eq!(commands(&effects), [(session, WorkerCmd::Interrupt)], "in the step that hears it");
    assert_eq!(row(h, job).status, JobStatus::Blocked);
    assert!(h.step(Input::Worker(session, interrupted())).is_empty(), "no end of the job");
    (job, session)
}

fn yes(h: &mut Harness) -> Vec<Effect> {
    let id = open(h);
    h.step(Input::User(UserInput::Approve(id)))
}

fn no(h: &mut Harness) -> Vec<Effect> {
    let id = open(h);
    h.step(Input::User(UserInput::Deny(id)))
}

fn prompt(session: WorkerSessionId, text: &str) -> (WorkerSessionId, WorkerCmd) {
    (session, WorkerCmd::Prompt { text: text.to_owned() })
}

/// Whether a step has no session do anything.
fn idle(effects: &[Effect]) -> bool {
    commands(effects).is_empty()
}

/// The jobs that a step said wait, and for what.
fn queued(effects: &[Effect]) -> Vec<(JobId, QueueReason)> {
    let of = |event: &&BusEvent| {
        if let BusEvent::JobQueued { job, reason } = event { Some((*job, *reason)) } else { None }
    };
    events(effects).iter().filter_map(of).collect()
}

#[test]
fn a_running_job_stops_at_once_and_goes_on_with_the_yes() {
    let mut h = Harness::new();
    let (job, session) = stopped(&mut h);
    let words = "Your Claude plan's limit is used up until 3:45 pm, and answers cost usage credits \
                 until then. The report waits. Shall I go on with credits?";
    assert_eq!(at_the_pause(&mut h), words);
    let effects = yes(&mut h);
    assert_eq!(commands(&effects), [prompt(session, GO_ON)]);
    assert_eq!(row(&h, job).status, JobStatus::Running);
    h.step(Input::Worker(session, init()));
    h.step(Input::Worker(session, finished()));
    assert_eq!(row(&h, job).status, JobStatus::Completed, "with the turn that went on");
    assert_eq!(announcements(&mut h).len(), 1);
}

#[test]
fn the_yes_can_come_before_the_interrupted_turn_has_ended() {
    let mut h = Harness::new();
    let (job, session) = report(&mut h);
    h.step(paid_in(session, false));
    at_the_pause(&mut h);
    assert_eq!(commands(&yes(&mut h)), [prompt(session, GO_ON)]);
    h.step(Input::Worker(session, interrupted()));
    assert_eq!(row(&h, job).status, JobStatus::Running, "the turn that goes on is still to come");
    h.step(Input::Worker(session, finished()));
    assert_eq!(row(&h, job).status, JobStatus::Completed);
}

#[test]
fn a_job_that_was_done_before_the_interrupt_came_is_done() {
    let mut h = Harness::new();
    let (job, session) = report(&mut h);
    h.step(paid_in(session, false));
    h.step(Input::Worker(session, finished()));
    assert_eq!(row(&h, job).status, JobStatus::Completed, "nothing is left to pay for");
    let words = at_a_pause(&mut h).join(" ");
    assert!(words.contains("until then. Shall I go on with them?"), "nor to wait: {words}");
}

#[test]
fn a_job_whose_call_was_given_up_meanwhile_fails() {
    let mut h = Harness::new();
    let (job, session) = report(&mut h);
    h.step(paid_in(session, false));
    let problem = ServiceProblem::Unreachable;
    let failed = Some(FailedCall { problem, retry_in_ms: None, starts_over: false });
    h.step(Input::Worker(session, WorkerEvent::Service { failed }));
    h.step(Input::Worker(session, interrupted()));
    assert_eq!(row(&h, job).status, JobStatus::Failed);
}

/// The words of a steer are the next turn's, which the CLI holds until the first has ended.
#[test]
fn no_turn_of_a_job_that_waits_goes_on() {
    let mut h = Harness::new();
    let (job, session) = report(&mut h);
    let turn = ask_brain(&mut h, "Eileen, tell the report to add a chart");
    let args =
        json!({ "job": { "name": "the report" }, "action": { "steer": { "text": "A chart." } } });
    assert_eq!(commands(&h.step(control(turn, args))).len(), 2);
    let stop = [(session, WorkerCmd::Interrupt)];
    assert_eq!(commands(&h.step(paid(RESET))), stop);
    assert_eq!(commands(&h.step(Input::Worker(session, interrupted()))), stop, "the steer's");
    let tool = WorkerEvent::ToolUse {
        tool_use_id: "t".to_owned(),
        name: "Read".to_owned(),
        input: Untrusted::new(json!({})),
    };
    assert_eq!(commands(&h.step(Input::Worker(session, tool))), stop, "it went on all the same");
    assert!(idle(&h.step(Input::Worker(session, interrupted()))));
    assert_eq!(row(&h, job).status, JobStatus::Blocked);
}

#[test]
fn a_no_leaves_it_waiting_until_the_limit_resets() {
    let mut h = Harness::new();
    let (job, session) = stopped(&mut h);
    at_the_pause(&mut h);
    assert!(idle(&no(&mut h)));
    assert_eq!((asks(&h), row(&h, job).status), (None, JobStatus::Blocked));
    let (_, now) = h.now();
    let left_us = RESET.unwrap().0 - now.0;
    h.wait(u64::try_from(left_us / 1_000).unwrap() - 1);
    assert!(idle(&h.step(Input::User(UserInput::SetMute(false)))), "not yet");
    h.wait(1);
    let effects = h.step(Input::User(UserInput::SetMute(false)));
    assert_eq!(commands(&effects), [prompt(session, GO_ON)], "by itself");
    assert_eq!(row(&h, job).status, JobStatus::Running);
}

/// The end that is taken for it is a guess, and nothing that the user has not allowed is paid for on
/// a guess.
#[test]
fn a_job_does_not_go_on_by_itself_when_nobody_knows_the_reset() {
    let mut h = Harness::new();
    let (job, session) = report(&mut h);
    let usage = on_credits(false, None);
    h.step(Input::Worker(session, WorkerEvent::RateLimit(usage)));
    h.step(Input::Worker(session, interrupted()));
    at_the_pause(&mut h);
    no(&mut h);
    h.wait(5 * 60 * 60_000);
    let effects = h.step(Input::User(UserInput::SetMute(false)));
    assert!(idle(&effects));
    assert_eq!(row(&h, job).status, JobStatus::Blocked);
    let words = "Your Claude plan's limit is used up, and answers cost usage credits until it \
                 resets. The report waits. Shall I go on with credits?";
    assert_eq!(h.hear(&effects).join(" "), words, "she asks again");
    assert_eq!(commands(&yes(&mut h)), [prompt(session, GO_ON)]);
}

/// Nothing else has to happen for that.
#[test]
fn a_timer_is_set_for_the_reset_that_a_job_waits_for() {
    let mut h = Harness::new();
    let (_, session) = report(&mut h);
    let (mono, now) = h.now();
    h.step(paid_in(session, false));
    let (timer, at) = h.core.timers.live[&TimerKind::Reset];
    let left_us = u64::try_from(RESET.unwrap().0 - now.0).unwrap();
    assert_eq!(at.0, mono.0 + left_us * 1_000);
    h.step(Input::Worker(session, interrupted()));
    // The wall clock was set back by a minute, so the timer comes too early.
    h.wait(left_us / 1_000 - 60_000);
    let effects = h.step(Input::Timer(timer));
    assert!(idle(&effects));
    let (again, _) = h.core.timers.live[&TimerKind::Reset];
    assert_ne!(again, timer, "for the minute that is left");
    h.wait(60_000);
    assert_eq!(commands(&h.step(Input::Timer(again))), [prompt(session, GO_ON)]);
}

#[test]
fn a_session_that_is_not_ready_gets_its_job_with_the_yes() {
    for ready_first in [true, false] {
        let mut h = Harness::new();
        let (job, session) = start(&mut h, "general", "the report");
        let effects = h.step(paid(RESET));
        assert_eq!(queued(&effects), [(job, QueueReason::Plan)]);
        assert!(idle(&effects), "nothing is under way");
        if ready_first {
            assert!(idle(&h.step(Input::Worker(session, worker_ready()))));
        }
        at_the_pause(&mut h);
        let mut effects = yes(&mut h);
        if !ready_first {
            assert!(idle(&effects), "still to come");
            effects = h.step(Input::Worker(session, worker_ready()));
        }
        let bound = commands(&effects);
        assert!(
            matches!(bound.as_slice(), [(to, WorkerCmd::Bind(JobBinding { job: of, .. }))] if *to == session && *of == job),
            "{bound:?}"
        );
        assert_eq!(row(&h, job).status, JobStatus::Running);
    }
}

#[test]
fn a_job_that_comes_in_the_answer_that_cost_extra_gets_no_session() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, write the report");
    h.step(paid(RESET));
    let effects = h.step(dispatch_from(BRAIN, addressed(turn), job_args("general", "the report")));
    let (job, _, _) = accepted_all(&effects).remove(0);
    assert_eq!((queued(&effects), starts(&effects).len()), (vec![(job, QueueReason::Plan)], 0));
    let (is_error, text) = tool_reply(&effects).unwrap();
    assert!(!is_error && text.contains("it waits: going on would cost paid usage credits"));
    let effects = h.step(done(turn));
    assert_eq!(replies(&effects), ["The report is ready to start."], "if the brain says nothing");
    h.hear(&effects);
    let words = "Your Claude plan's limit is used up until 3:45 pm, and that answer cost usage \
                 credits. The report waits. Shall I go on with credits?";
    assert_eq!(at_the_pause(&mut h), words);
    let effects = yes(&mut h);
    let (session, spec) = starts(&effects).remove(0);
    assert_eq!(spec.model, row(&h, job).model);
    h.step(Input::Worker(session, worker_ready()));
    assert_eq!(row(&h, job).status, JobStatus::Running);
}

/// It has no session to end.
#[test]
fn a_job_that_waits_can_be_cancelled() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, create a file called hello dot txt");
    h.step(paid(RESET));
    let effects =
        h.step(dispatch_from(BRAIN, addressed(turn), job_args("general", "the hello file")));
    let (job, _, _) = accepted_all(&effects).remove(0);
    let effects = h.step(done(turn));
    h.hear(&effects);
    at_the_pause(&mut h);
    let effects = h.say("Eileen, cancel the hello file");
    assert_eq!((row(&h, job).status, commands(&effects).len()), (JobStatus::Cancelled, 0));
    assert!(!asks(&h).unwrap().summary.contains("hello"), "{:?}", asks(&h));
}

/// The brain has another model, so the user can still ask.
#[test]
fn a_limit_of_a_jobs_model_stops_that_job_alone() {
    let mut h = Harness::new();
    let (report, session) = report(&mut h);
    let effects = h.step(paid_in(session, true));
    assert_eq!(commands(&effects), [(session, WorkerCmd::Interrupt)]);
    h.step(Input::Worker(session, interrupted()));
    let words = "Your Claude plan's limit for the model that the report uses is used up until 3:45 \
                 pm, so it waits. Shall I go on with usage credits?";
    assert_eq!(at_the_pause(&mut h), words);
    let turn = ask_brain(&mut h, "Eileen, tell the report to add a chart");
    let args = json!({ "job": { "name": "the report" }, "action": { "steer": { "text": "Add a chart." } } });
    let effects = h.step(control(turn, args));
    let (is_error, text) = tool_reply(&effects).unwrap();
    assert!(
        !is_error && text.starts_with("Told the report, which waits. The plan's limit is used up"),
        "{text}"
    );
    assert!(idle(&effects), "the words wait too");
    let effects = h.step(done(turn));
    assert_eq!(replies(&effects), ["Told the report, which waits."]);
    let effects = yes(&mut h);
    let text = format!("{GO_ON}\n\nThe user added: Add a chart.");
    assert_eq!(commands(&effects), [prompt(session, &text)]);
    assert_eq!(row(&h, report).status, JobStatus::Running);
}

/// On a Mac no click passes for the user's own yet. A yes with her name would go to the brain, or
/// bring back the question about its limit that the user has said no to.
#[test]
fn a_refused_click_on_a_jobs_question_has_the_user_get_it_asked_again() {
    for declined in [false, true] {
        let mut h = Harness::new();
        let (job, session) = report(&mut h);
        if declined {
            let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
            h.step(Input::Brain(BrainEvent::RateLimit(on_credits(true, RESET))));
            let effects = h.step(done(turn));
            h.hear(&effects);
            at_the_pause(&mut h);
            no(&mut h);
        }
        h.step(paid_in(session, true));
        h.step(Input::Worker(session, interrupted()));
        assert!(at_the_pause(&mut h).contains("the report"), "about the job");
        h.wait(21_000);
        let id = open(&h);
        h.step(click(id, true, false));
        let why = "I can't tell that this click was yours, so it answers nothing.";
        let again = "Say \"go on\" with my name, and I'll ask again.";
        assert_eq!(hint(&h), Some(format!("{why} {again}").as_str()), "declined: {declined}");
        let effects = h.say("Eileen, go on");
        assert!(idle(&effects), "{effects:?}");
        h.hear(&effects);
        assert_eq!(hint(&h), Some(format!("{why} Say yes or no.").as_str()));
        h.wait(1_000);
        assert_eq!(commands(&h.say("Yes.")), [prompt(session, GO_ON)]);
        assert_eq!(row(&h, job).status, JobStatus::Running);
    }
}

/// Without a speaker no answer is ever heard, so the last one would come before her question each
/// time.
#[test]
fn without_a_speaker_go_on_brings_the_question_and_not_the_unheard_answer() {
    let mut h = Harness::new();
    let (_, session) = report(&mut h);
    h.step(paid_in(session, true));
    lose(&mut h);
    let turn = ask_brain(&mut h, "Eileen, how deep is it?");
    h.step(delta(turn, "Two miles."));
    h.step(done(turn));
    lose(&mut h);
    assert_eq!(h.hud_line(), Some("Two miles."));
    let effects = h.say("Eileen, go on");
    let (_, clauses) = spoken(&effects).remove(0);
    assert!(clauses.concat().contains("the report"), "{clauses:?}");
}

/// The settings and the user can call it by its short name, or as the vendor does in full.
/// The user's own questions do not wait, so hers is about the job alone.
#[test]
fn a_yes_that_does_not_count_gets_the_question_about_the_job_again() {
    let mut h = Harness::new();
    let (_, session) = report(&mut h);
    h.step(paid_in(session, true));
    assert!(at_the_pause(&mut h).contains("Shall I go on with usage credits?"));
    h.wait(1_000);
    let plays = |playing| Input::Activity(ActivityEvent::OtherAudio { playing });
    h.step(plays(true));
    let question = open(&h);
    let effects = h.say("Eileen, yes.");
    let words = h.hear(&effects).join(" ");
    assert!(words.starts_with("Shall I go on with usage credits?"), "{words}");
    assert_eq!(open(&h), question, "it stays the one question");
    assert!(idle(&effects), "the job still waits");
    h.step(plays(false));
    h.wait(1_000);
    assert_eq!(commands(&h.say("yes")), [prompt(session, GO_ON)]);
}

#[test]
fn a_limit_of_a_model_counts_it_by_each_of_its_names() {
    for (model, waits) in
        [("haiku", true), ("claude-haiku-5-5[1m]", true), ("claude-opus-5-6", false)]
    {
        let mut h = Harness::new();
        let turn = ask_brain(&mut h, "Eileen, write the report");
        let mut args = job_args("general", "the report");
        args["model"] = json!(model);
        let effects = h.step(dispatch_from(BRAIN, addressed(turn), args));
        let (job, _, _) = accepted_all(&effects).remove(0);
        let effects = h.step(Input::Brain(BrainEvent::RateLimit(on_credits(true, RESET))));
        assert_eq!(!queued(&effects).is_empty(), waits, "{model} of {job}");
    }
}

/// Its turn ended before the interrupt came, so there is nothing to go on with but what the user
/// added.
#[test]
fn what_the_user_adds_to_a_job_that_was_done_in_time_is_not_lost() {
    let mut h = Harness::new();
    let (job, session) = report(&mut h);
    h.step(paid_in(session, true));
    let turn = ask_brain(&mut h, "Eileen, tell the report to add a chart");
    let args = json!({ "job": { "name": "the report" }, "action": { "steer": { "text": "Add a chart." } } });
    h.step(control(turn, args));
    h.step(done(turn));
    h.step(Input::Worker(session, finished()));
    assert_eq!(row(&h, job).status, JobStatus::Blocked);
    at_the_pause(&mut h);
    assert_eq!(commands(&yes(&mut h)), [prompt(session, "Add a chart.")]);
    assert_eq!(row(&h, job).status, JobStatus::Running);
    h.step(Input::Worker(session, finished()));
    assert_eq!(row(&h, job).status, JobStatus::Completed);
}

#[test]
fn asked_for_after_a_no_the_job_brings_the_question_back() {
    let mut h = Harness::new();
    let (_, session) = report(&mut h);
    h.step(paid_in(session, true));
    h.step(Input::Worker(session, interrupted()));
    at_the_pause(&mut h);
    no(&mut h);
    at_a_pause(&mut h);
    assert_eq!(asks(&h), None, "not by itself");
    let turn = ask_brain(&mut h, "Eileen, go on with the report");
    let args =
        json!({ "job": { "name": "the report" }, "action": { "steer": { "text": "Go on." } } });
    h.step(control(turn, args));
    let mut effects = h.step(delta(turn, "I asked it to."));
    effects.extend(h.step(done(turn)));
    h.hear(&effects);
    assert!(at_the_pause(&mut h).ends_with("so it waits. Shall I go on with usage credits?"));
}

#[test]
fn the_question_goes_with_the_job_that_it_was_for() {
    let mut h = Harness::new();
    let (_, session) = report(&mut h);
    h.step(paid_in(session, true));
    at_the_pause(&mut h);
    let id = open(&h);
    let effects = h.step(Input::Worker(session, finished()));
    let over = |event: &&BusEvent| matches!(event, BusEvent::ApprovalExpired { approval } if *approval == id);
    assert!(events(&effects).iter().any(over), "{effects:?}");
    assert_eq!(asks(&h), None);
}

/// Each limit is asked about once, the user's own questions first.
#[test]
fn a_yes_to_one_limit_is_none_to_another() {
    let mut h = Harness::new();
    let (job, session) = report(&mut h);
    h.step(paid_in(session, true));
    h.step(Input::Worker(session, interrupted()));
    at_the_pause(&mut h);
    let later = WallTime(RESET.unwrap().0 + 300 * MINUTE_US);
    let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
    h.step(Input::Brain(BrainEvent::RateLimit(on_credits(false, Some(later)))));
    let mut effects = h.step(delta(turn, "Two miles."));
    effects.extend(h.step(done(turn)));
    h.hear(&effects);
    let words = at_the_pause(&mut h);
    assert!(words.starts_with("Your Claude plan's limit is used up until 8:45 pm"), "{words}");
    assert!(!words.contains("report"), "it waits for two: {words}");
    assert!(idle(&yes(&mut h)), "the other one holds it still");
    assert!(brain_turn(&h.say("Eileen, how cold is it?")).is_some());
    let turn = h.core.brain.live_turn().unwrap().0;
    let effects = h.step(done(turn));
    h.hear(&effects);
    let words = at_the_pause(&mut h);
    assert!(words.contains("for the model that the report uses"), "{words}");
    assert_eq!(commands(&yes(&mut h)), [prompt(session, GO_ON)]);
    assert_eq!(row(&h, job).status, JobStatus::Running);
}

/// While the plan's own limit holds everything, a yes to a job's model alone would change nothing.
#[test]
fn after_a_no_to_the_plan_she_asks_about_a_jobs_model_once_the_plan_is_back() {
    let mut h = Harness::new();
    let (job, session) = report(&mut h);
    answered(&mut h, RESET);
    let later = WallTime(RESET.unwrap().0 + 300 * MINUTE_US);
    let usage = on_credits(true, Some(later));
    h.step(Input::Worker(session, WorkerEvent::RateLimit(usage)));
    h.step(Input::Worker(session, interrupted()));
    at_the_pause(&mut h);
    no(&mut h);
    at_a_pause(&mut h);
    assert_eq!(asks(&h), None);
    let (_, now) = h.now();
    h.wait(u64::try_from((RESET.unwrap().0 - now.0) / 1_000).unwrap());
    let words = at_the_pause(&mut h);
    assert!(
        words.contains("for the model that the report uses is used up until 8:45 pm"),
        "{words}"
    );
    assert_eq!(row(&h, job).status, JobStatus::Blocked);
    assert_eq!(commands(&yes(&mut h)), [prompt(session, GO_ON)]);
}

/// The user asked for it a moment ago, so she says that it waits too, and there is as much time for
/// the answer as there was at first.
#[test]
fn a_job_that_comes_while_she_asks_joins_the_question() {
    let mut h = Harness::new();
    let (_, session) = report(&mut h);
    h.step(paid_in(session, true));
    h.step(Input::Worker(session, interrupted()));
    at_the_pause(&mut h);
    let id = open(&h);
    h.wait(5 * 60_000);
    let turn = ask_brain(&mut h, "Eileen, write the letter");
    let effects = h.step(dispatch_from(BRAIN, addressed(turn), job_args("general", "the letter")));
    let (letter, _, _) = accepted_all(&effects).remove(0);
    assert_eq!(queued(&effects), [(letter, QueueReason::Plan)]);
    let (_, now) = h.now();
    let mut effects = h.step(delta(turn, "I will."));
    effects.extend(h.step(done(turn)));
    h.hear(&effects);
    let words = at_the_pause(&mut h);
    assert!(words.contains("that the report and the letter use is used up"), "{words}");
    assert_eq!(open(&h), id, "it is the same question");
    assert_eq!(asks(&h).unwrap().deadline.0, now.0 + 30 * MINUTE_US);
    assert!(at_the_pause(&mut h).is_empty(), "once");
}

/// A yes is to the last thing that she said.
#[test]
fn a_yes_to_something_else_that_she_asks_puts_no_job_to_work() {
    let mut h = Harness::new();
    let (job, session) = report(&mut h);
    h.step(paid_in(session, true));
    h.step(Input::Worker(session, interrupted()));
    at_the_pause(&mut h);
    h.wait(1_000);
    let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
    let mut effects = h.step(delta(turn, "Do you mean by car?"));
    effects.extend(h.step(done(turn)));
    h.hear(&effects);
    h.wait(1_000);
    assert!(idle(&h.say("Yes.")));
    let effects = h.say("Eileen, yes.");
    assert!(brain_turn(&effects).is_some() && idle(&effects), "{effects:?}");
    assert_eq!(row(&h, job).status, JobStatus::Blocked);
    assert!(asks(&h).is_some(), "it waits for its own answer");
}

/// Talk that was not for her cut an answer whose last word the user had heard, so there is no rest of
/// it to say. Only a "go on" of the user's has her ask again then.
#[test]
fn talk_that_was_not_for_her_is_no_reason_to_ask_again() {
    let mut h = Harness::new();
    let (_, session) = report(&mut h);
    h.step(paid_in(session, true));
    h.step(Input::Worker(session, interrupted()));
    at_the_pause(&mut h);
    h.wait(30_000);
    let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
    let (speak, _) = spoken(&h.step(delta(turn, "Two miles. "))).remove(0);
    h.step(done(turn));
    h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause: 0, chars: 10, samples: 1_000 }));
    h.wait(500);
    let mut effects = h.say("want some coffee");
    let stopped = PlaybackEvent::Stopped { speak, clause: 0, samples_played: 1_000 };
    effects.extend(h.step(Input::Playback(stopped)));
    let (turn, _) = brain_turn(&effects).expect("the brain decides");
    let effects = h.step(done(turn));
    assert!(spoken(&effects).is_empty(), "it had nothing to say to that: {effects:?}");
    assert!(asks(&h).is_some());
}

#[test]
fn a_fan_out_waits_under_its_own_name_and_all_of_it_goes_on() {
    let mut h = Harness::new();
    let (jobs, sessions) = launch(&mut h, 3);
    for session in &sessions {
        h.step(Input::Worker(*session, worker_ready()));
        h.step(Input::Worker(*session, init()));
    }
    let effects = h.step(paid_in(sessions[0], false));
    let all = |cmd: &WorkerCmd| sessions.iter().map(|to| (*to, cmd.clone())).collect::<Vec<_>>();
    assert_eq!(commands(&effects), all(&WorkerCmd::Interrupt));
    assert_eq!(row(&h, jobs[0]).status, JobStatus::Running, "the whole is as it was");
    for session in &sessions {
        h.step(Input::Worker(*session, interrupted()));
    }
    let words = at_the_pause(&mut h);
    assert!(words.contains("until then. Flaky login tests waits. Shall I go on"), "{words}");
    assert_eq!(commands(&yes(&mut h)), all(&WorkerCmd::Prompt { text: GO_ON.to_owned() }));
}

/// The user hears which agent has the words and which one waits, and is asked about that one's model
/// again, not about the model of the whole.
#[test]
fn a_steer_to_a_fan_out_names_the_agents_that_wait() {
    let mut h = Harness::new();
    let (_, sessions) = launch(&mut h, 2);
    for session in &sessions {
        h.step(Input::Worker(*session, worker_ready()));
        h.step(Input::Worker(*session, init()));
    }
    let turn = ask_brain(&mut h, "Eileen, send agent two to a stronger model");
    let args =
        json!({ "job": { "name": "agent two" }, "action": { "reroute": { "depth": "deep" } } });
    let effects = h.step(control(turn, args));
    let (strong, _) = starts(&effects).remove(0);
    let effects = h.step(done(turn));
    h.hear(&effects);
    h.step(Input::Worker(strong, worker_ready()));
    h.step(Input::Worker(strong, init()));
    h.step(paid_in(strong, true));
    h.step(Input::Worker(strong, interrupted()));
    at_the_pause(&mut h);
    no(&mut h);
    let turn = ask_brain(&mut h, "Eileen, tell the login agents to skip the slow tests");
    let text = "Skip the slow tests.";
    let args =
        json!({ "job": { "name": "flaky login tests" }, "action": { "steer": { "text": text } } });
    let effects = h.step(control(turn, args));
    assert_eq!(
        commands(&effects),
        [(sessions[0], WorkerCmd::Interrupt), prompt(sessions[0], text)]
    );
    let (is_error, reply) = tool_reply(&effects).unwrap();
    let told = "Told flaky login tests; agent two waits. The plan's limit is used up";
    assert!(!is_error && reply.starts_with(told), "{reply}");
    let effects = h.step(done(turn));
    assert_eq!(replies(&effects), ["Told flaky login tests; agent two waits."]);
    h.hear(&effects);
    let words = at_the_pause(&mut h);
    assert!(words.contains("for the model that flaky login tests uses"), "{words}");
}

#[test]
fn many_jobs_are_counted_and_two_are_named() {
    let mut h = Harness::new();
    let (_, session) = report(&mut h);
    start(&mut h, "general", "the letter");
    answered(&mut h, RESET);
    let words = at_the_pause(&mut h);
    assert!(words.contains("credits. The report and the letter wait. Shall I go on"), "{words}");
    h.step(Input::Worker(session, interrupted()));

    let mut h = Harness::new();
    for title in ["the report", "the letter", "the budget"] {
        start(&mut h, "general", title);
    }
    answered(&mut h, RESET);
    let words = at_the_pause(&mut h);
    assert!(words.contains("credits. 3 of your jobs wait. Shall I go on"), "{words}");
}

#[test]
fn a_lookup_that_nobody_asked_for_ends() {
    let (mut h, turn, lookup) = looked_up_unasked("Eileen, I like streams");
    let effects = h.step(paid(RESET));
    assert_eq!(commands(&effects), [(lookup, WorkerCmd::Cancel)]);
    let mut effects = h.step(delta(turn, "I like them too."));
    effects.extend(h.step(done(turn)));
    h.hear(&effects);
    let words = at_the_pause(&mut h);
    assert!(words.ends_with("that answer cost usage credits. Shall I go on with them?"), "{words}");
}
