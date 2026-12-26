//! A job whose worker's calls to the model get no answer though its session runs, through
//! `Core::step` (BUILD.md section 2.3): its failure names the cause, in words that are true when
//! she says them, and a fan-out that fails for one cause says it once.

use eileen_contracts::bus::BusEvent;
use eileen_contracts::core_io::{Effect, Input, PlaybackEvent, UserInput};
use eileen_contracts::harness::{
    AccountProblem, FailedCall, ServiceProblem, WorkerEvent, WorkerRefusal,
};
use eileen_contracts::ids::{JobId, Untrusted, WallTime, WorkerSessionId};
use eileen_contracts::jobs::{Cost, Route};
use serde_json::json;

use super::calls::microphone;
use super::fan_out::launch;
use super::jobs::{finished, init, worker_ready};
use super::no_answer::looked_up_unasked;
use super::screen::{at_a_pause, hint};
use super::steering::{control, start};
use super::{AFTERNOON_US, Harness, ask_brain, done, events, spoken};

const MINUTE_US: i64 = 60_000_000;
const HOUR_MS: u64 = 3_600_000;
const OFFLINE: ServiceProblem = ServiceProblem::Unreachable;
const NOT_REACHED: &str = "Claude could not be reached";

/// The plan's limit, used up for `minutes` from the time that every test starts at, 3:05 pm.
const fn limit(model_only: bool, minutes: i64) -> ServiceProblem {
    let resets_at = Some(WallTime(AFTERNOON_US + minutes * MINUTE_US));
    ServiceProblem::LimitReached { model_only, resets_at }
}

const LIMIT: ServiceProblem = limit(false, 40);
const LIMIT_TOLD: &str = "your Claude plan's limit is used up until 3:45 pm";

/// A call of the session's got no answer, and the CLI waits `retry_in_ms` before the next, if any.
const fn no_answer(problem: ServiceProblem, retry_in_ms: Option<u32>) -> WorkerEvent {
    WorkerEvent::Service { failed: Some(FailedCall { problem, retry_in_ms, starts_over: false }) }
}

/// The turn ends with an error, for which the CLI has words of its own.
fn failed() -> WorkerEvent {
    let summary = Untrusted::new("API Error: something went wrong".to_owned());
    WorkerEvent::TurnDone { cost: Cost::default(), is_error: true, summary }
}

/// The CLI gives a call up for `problem`, and the turn with it.
fn gives_up(problem: ServiceProblem) -> [WorkerEvent; 2] {
    [no_answer(problem, None), failed()]
}

/// The harness killed the session for `reason`.
const fn refused(reason: WorkerRefusal) -> [WorkerEvent; 2] {
    [WorkerEvent::Refused { reason }, WorkerEvent::Exited { code: None }]
}

/// What a session's events do, one after the other.
fn send<const N: usize>(
    h: &mut Harness,
    session: WorkerSessionId,
    sent: [WorkerEvent; N],
) -> Vec<Effect> {
    sent.into_iter().flat_map(|event| h.step(Input::Worker(session, event))).collect()
}

/// A fan-out of `fanout` agents on the flaky login tests, all at work.
fn at_work(h: &mut Harness, fanout: u8) -> (Vec<JobId>, Vec<WorkerSessionId>) {
    let (jobs, sessions) = launch(h, fanout);
    for session in &sessions {
        send(h, *session, [worker_ready(), init()]);
    }
    (jobs, sessions)
}

/// The jobs that failed in `effects`, each with its cause.
fn failures(effects: &[Effect]) -> Vec<(JobId, String)> {
    let mut failures = Vec::new();
    for event in events(effects) {
        if let BusEvent::JobFailed { job, error } = event {
            failures.push((*job, error.clone()));
        }
    }
    failures
}

/// Every line that she says from now on, with a pause before each.
fn told_from_now_on(h: &mut Harness) -> Vec<String> {
    std::iter::from_fn(|| Some(at_a_pause(h).join(" ")).filter(|line| !line.is_empty())).collect()
}

/// Every line that she says in `effects` and from then on: after a second without a word, one that
/// comes is said at once.
fn told_from(h: &mut Harness, effects: &[Effect]) -> Vec<String> {
    let at_once = spoken(effects).into_iter().map(|(_, clauses)| clauses.join(" ")).collect();
    h.hear(effects);
    [at_once, told_from_now_on(h)].concat()
}

#[test]
fn a_job_whose_calls_got_no_answer_names_the_cause() {
    for (problem, told) in [
        (LIMIT, LIMIT_TOLD),
        (
            ServiceProblem::LimitReached { model_only: false, resets_at: None },
            "your Claude plan's limit is used up",
        ),
        (limit(false, 48 * 60), "your Claude plan's limit is used up until Saturday at 3:05 pm"),
        (limit(true, 40), "your Claude plan's limit for its model is used up until 3:45 pm"),
        (OFFLINE, NOT_REACHED),
        (ServiceProblem::Busy, "Claude was having trouble"),
    ] {
        let mut h = Harness::new();
        let (job, session) = start(&mut h, "general", "the hello file");
        let calls =
            [worker_ready(), init(), no_answer(problem, Some(500)), no_answer(problem, None)];
        assert_eq!(failures(&send(&mut h, session, calls)), [], "its turn has yet to end");
        let ended = send(&mut h, session, [failed()]);
        assert_eq!(failures(&ended), [(job, told.to_owned())]);
        assert_eq!(told_from_now_on(&mut h), [format!("The hello file failed: {told}.")]);
    }
}

/// A turn can fail for another reason after a call that got no answer.
#[test]
fn only_a_call_that_was_given_up_is_why_a_job_failed() {
    let got_through = || WorkerEvent::Service { failed: None };
    let cases = [
        ([no_answer(LIMIT, Some(500)), failed()], "the worker reported an error"),
        ([got_through(), failed()], "the worker reported an error"),
        (
            [no_answer(LIMIT, None), WorkerEvent::Exited { code: Some(1) }],
            "the worker stopped before it finished",
        ),
    ];
    for (events, told) in cases {
        let mut h = Harness::new();
        let (job, session) = start(&mut h, "general", "the hello file");
        send(&mut h, session, [worker_ready(), init(), no_answer(LIMIT, None)]);
        assert_eq!(failures(&send(&mut h, session, events)), [(job, told.to_owned())]);
    }
}

#[test]
fn a_call_of_a_turn_that_a_steer_ended_is_not_why_the_next_one_failed() {
    let mut h = Harness::new();
    let (job, session) = start(&mut h, "coding", "the test agent");
    send(&mut h, session, [worker_ready(), init()]);
    let turn = ask_brain(&mut h, "Eileen, tell it to skip the slow tests");
    let text = "skip the slow tests";
    let steer = json!({ "job": { "name": "it" }, "action": { "steer": { "text": text } } });
    h.step(control(turn, steer));
    h.step(done(turn));
    let interrupted = send(&mut h, session, gives_up(LIMIT));
    assert_eq!(failures(&interrupted), [], "the steer's own turn is to come");
    let ended = send(&mut h, session, [failed()]);
    assert_eq!(failures(&ended), [(job, "the worker reported an error".to_owned())]);
}

/// It can wait for hours: muted at 11:50 pm, on a limit that is used up until 3:00 am.
#[test]
fn a_time_is_put_into_words_when_the_user_hears_it() {
    for (unmuted_after_ms, told) in [
        (0, "is used up until tomorrow at 3:00 am"),
        (HOUR_MS, "is used up until 3:00 am"),
        (4 * HOUR_MS, "was used up"),
    ] {
        let mut h = Harness::new();
        let (_, session) = start(&mut h, "general", "the report");
        send(&mut h, session, [worker_ready(), init()]);
        h.now_ms = 525 * 60_000;
        h.step(Input::User(UserInput::SetMute(true)));
        send(&mut h, session, gives_up(limit(false, 715)));
        h.wait(unmuted_after_ms);
        h.step(Input::User(UserInput::SetMute(false)));
        let line = format!("The report failed: your Claude plan's limit {told}.");
        assert_eq!(told_from_now_on(&mut h), [line]);
    }
}

/// So does one that waits for a speaker, on the HUD and again when a lost one cut it off.
#[test]
fn a_time_is_put_into_words_again_when_a_line_is_said_again() {
    let mut h = Harness::new();
    let (_, session) = start(&mut h, "general", "the report");
    send(&mut h, session, [worker_ready(), init()]);
    send(&mut h, session, gives_up(LIMIT));
    h.wait(1_000);
    let begun = h.step(Input::User(UserInput::SetMute(false)));
    assert_eq!(spoken(&begun)[0].1.join(" "), format!("The report failed: {LIMIT_TOLD}."));
    h.step(Input::Playback(PlaybackEvent::Stalled));
    h.wait(5_000);
    h.step(Input::User(UserInput::SetMute(false)));
    assert_eq!(h.hud_line(), Some(&*format!("The report failed: {LIMIT_TOLD}.")));
    h.wait(HOUR_MS);
    h.step(Input::Playback(PlaybackEvent::DeviceChanged));
    let over = "The report failed: your Claude plan's limit was used up.";
    assert_eq!(told_from_now_on(&mut h), [over]);
}

type End = fn() -> [WorkerEvent; 2];

/// The pauses between them are long enough for a line of its own for each.
#[test]
fn a_fan_out_whose_agents_all_fail_for_one_cause_says_it_once() {
    let signed_out = || {
        let message = Untrusted::new("Not logged in \u{b7} Please run /login".to_owned());
        [WorkerEvent::AuthFailed { message }, failed()]
    };
    let causes: [(End, &str); 6] = [
        (|| gives_up(OFFLINE), NOT_REACHED),
        (|| gives_up(LIMIT), LIMIT_TOLD),
        (signed_out, "Claude is not signed in"),
        (|| refused(WorkerRefusal::CliNotFound), "Eileen found no Claude Code to start"),
        (
            || refused(WorkerRefusal::CliTooOld),
            "the worker's program needs an update before Eileen can use it safely",
        ),
        (
            || refused(WorkerRefusal::Account(AccountProblem::OnHold)),
            "your Claude account is on hold",
        ),
    ];
    for (end, told) in causes {
        let mut h = Harness::new();
        let (jobs, sessions) = at_work(&mut h, 3);
        let (mut failed, mut lines) = (Vec::new(), Vec::new());
        for session in sessions {
            assert!(lines.is_empty(), "others may fail for the same: {lines:?}");
            let ended = send(&mut h, session, end());
            failed.extend(failures(&ended));
            lines = told_from(&mut h, &ended);
        }
        let agents_first = [jobs[1], jobs[2], jobs[3], jobs[0]];
        assert_eq!(failed, agents_first.map(|job| (job, told.to_owned())));
        assert_eq!(lines, [format!("Flaky login tests failed: {told}.")]);
    }
}

/// Two agents can hear of one limit with different times, or with none.
#[test]
fn one_limit_is_one_cause_whatever_time_it_was_told_with() {
    let no_time = ServiceProblem::LimitReached { model_only: false, resets_at: None };
    for limits in [[limit(false, 39), LIMIT, no_time], [no_time, LIMIT, limit(false, 39)]] {
        let mut h = Harness::new();
        let (_, sessions) = at_work(&mut h, 3);
        for (session, limit) in sessions.into_iter().zip(limits) {
            send(&mut h, session, gives_up(limit));
        }
        assert_eq!(told_from_now_on(&mut h), [format!("Flaky login tests failed: {LIMIT_TOLD}.")]);
    }
}

#[test]
fn what_failed_some_agents_is_said_once_with_how_the_others_ended() {
    const STOPPED: End = || [init(), WorkerEvent::Exited { code: Some(1) }];
    const DONE: End = || [init(), finished()];
    const LOST: End = || gives_up(OFFLINE);
    let stopped = |agent| format!("Agent {agent} failed: the worker stopped before it finished.");
    let cases = [
        (
            [DONE, DONE, LOST],
            vec![
                "Flaky login tests is done: 2 of 3 agents finished. The other failed: Claude \
                  could not be reached."
                    .to_owned(),
            ],
        ),
        (
            [LOST, DONE, LOST],
            vec![
                "Flaky login tests is done: 1 of 3 agents finished. The others failed: Claude \
                  could not be reached."
                    .to_owned(),
            ],
        ),
        (
            [STOPPED, LOST, DONE],
            vec![
                stopped("one"),
                "Flaky login tests is done: 1 of 3 agents finished. One of the others failed: \
                 Claude could not be reached."
                    .to_owned(),
            ],
        ),
        (
            [LOST, LOST, STOPPED],
            vec![
                stopped("three"),
                "Flaky login tests failed: no agent finished. 2 of them failed: Claude could not \
                 be reached."
                    .to_owned(),
            ],
        ),
    ];
    for (ends, told) in cases {
        let mut h = Harness::new();
        let (_, sessions) = at_work(&mut h, 3);
        let mut lines = Vec::new();
        for (session, end) in sessions.into_iter().zip(ends) {
            let ended = send(&mut h, session, end());
            lines.extend(told_from(&mut h, &ended));
        }
        assert_eq!(lines, told);
    }
}

/// The router sends every job of v0.1 to Claude, so the test puts one agent on its route itself.
#[test]
fn the_trouble_of_one_vendor_is_told_apart_from_another_s() {
    let limit = "your Codex plan's limit is used up until 3:45 pm";
    for (problem, claude, codex) in [
        (OFFLINE, NOT_REACHED, "Codex could not be reached"),
        (ServiceProblem::Busy, "Claude was having trouble", "Codex was having trouble"),
        (LIMIT, LIMIT_TOLD, limit),
    ] {
        let mut h = Harness::new();
        let (jobs, sessions) = at_work(&mut h, 3);
        h.core.jobs.registry.get_mut(jobs[3]).unwrap().route = Route::CODEX;
        let mut failed = Vec::new();
        for session in sessions {
            failed.extend(failures(&send(&mut h, session, gives_up(problem))));
        }
        let why = |index: usize, why: &str| (jobs[index], why.to_owned());
        assert_eq!(failed[..3], [why(1, claude), why(2, claude), why(3, codex)]);
        let told = told_from_now_on(&mut h).join(" ");
        assert!(told.contains(claude) && told.contains(codex), "{told}");
    }
}

/// The router sends every job of v0.1 to Claude, so the test puts the job on its route itself.
#[test]
fn a_worker_that_cannot_go_on_is_named_by_the_route_of_its_job() {
    let account = |problem| WorkerEvent::Refused { reason: WorkerRefusal::Account(problem) };
    let signed_out = WorkerEvent::AuthFailed { message: Untrusted::new("401".to_owned()) };
    let not_there = WorkerEvent::Refused { reason: WorkerRefusal::CliNotFound };
    let old = WorkerEvent::Refused { reason: WorkerRefusal::CliTooOld };
    let off = account(AccountProblem::SubscriptionOff);
    let cases = [
        (not_there, "Eileen found no {} to start"),
        (old, "{}'s program needs an update before Eileen can use it safely"),
        (account(AccountProblem::Unpaid), "your {} account has a bill to pay or no credit left"),
        (account(AccountProblem::OnHold), "your {} account is on hold"),
        (account(AccountProblem::Unverified), "your {} account has to be verified first"),
        (off, "your organization does not let {} use its plan"),
        (signed_out, "{} is not signed in"),
    ];
    for (route, name) in [(Route::CODEX, "Codex"), (Route::new("qwen").unwrap(), "qwen")] {
        for (event, why) in &cases {
            let mut h = Harness::new();
            let (job, session) = start(&mut h, "general", "the hello file");
            h.core.jobs.registry.get_mut(job).unwrap().route = route;
            let ended = h.step(Input::Worker(session, event.clone()));
            let error = why.replace("{}", name);
            assert_eq!(events(&ended), [&BusEvent::JobFailed { job, error }]);
        }
    }
}

/// What goes wrong with a worker itself is not what another failed for, though both have the same
/// name for it.
#[test]
fn agents_that_fail_for_different_causes_are_each_told_of() {
    const LIMITED: (End, &str) = (|| gives_up(LIMIT), LIMIT_TOLD);
    const BUSY: (End, &str) = (|| gives_up(ServiceProblem::Busy), "Claude was having trouble");
    const SLOW: (End, &str) =
        (|| refused(WorkerRefusal::TimedOut), "the worker took too long to start");
    const NO_TOOLS: (End, &str) = (
        || refused(WorkerRefusal::EileenNotConnected),
        "the worker could not reach Eileen's tools",
    );
    const NOTES: (End, &str) = (
        || refused(WorkerRefusal::MemoryPathReported),
        "the worker reported a notes folder Eileen did not give it",
    );
    const MEMORY: (End, &str) = (
        || [WorkerEvent::MemoryLimit { limit_mb: 1_024 }, WorkerEvent::Exited { code: None }],
        "it hit its memory limit of 1024 MB",
    );
    for ends in [[LIMITED, BUSY], [SLOW; 2], [NO_TOOLS; 2], [NOTES; 2], [MEMORY; 2]] {
        let mut h = Harness::new();
        let (_, sessions) = at_work(&mut h, 2);
        for (session, (end, _)) in sessions.into_iter().zip(ends) {
            send(&mut h, session, end());
        }
        let [(_, one), (_, two)] = ends;
        let told = format!(
            "Agent one failed: {one}. Agent two failed: {two}. Flaky login tests failed: no agent \
             finished."
        );
        assert_eq!(told_from_now_on(&mut h).join(" "), told);
    }
}

/// It is one piece of news, so what else waits keeps its place in the queue.
#[test]
fn agents_that_failed_for_one_cause_among_several_share_a_line() {
    let mut h = Harness::new();
    let (_, report) = start(&mut h, "general", "the report");
    send(&mut h, report, [worker_ready(), init()]);
    let (_, sessions) = at_work(&mut h, 8);
    h.step(Input::User(UserInput::SetMute(true)));
    send(&mut h, report, [finished()]);
    let (sooner, busy) = (limit(false, 39), ServiceProblem::Busy);
    let causes = [OFFLINE, sooner, OFFLINE, busy, OFFLINE, LIMIT, sooner];
    for (session, cause) in sessions[1..].iter().zip(causes) {
        send(&mut h, *session, gives_up(cause));
    }
    let ended = send(&mut h, sessions[0], gives_up(busy));
    assert_eq!(failures(&ended).len(), 2, "the last agent and the fan-out");
    h.step(Input::User(UserInput::SetMute(false)));
    assert_eq!(
        told_from_now_on(&mut h),
        [
            "The report is done. Claude says: Done.".to_owned(),
            format!(
                "Agent two, agent four and agent six failed: {NOT_REACHED}. Agent three, agent \
                 seven and agent eight failed: {LIMIT_TOLD}. Agent five and agent one failed: \
                 Claude was having trouble. Flaky login tests failed: no agent finished."
            ),
        ]
    );
}

#[test]
fn cancelling_the_last_agent_leaves_the_cause_of_the_others_to_be_told_once() {
    let mut h = Harness::new();
    let (_, sessions) = at_work(&mut h, 3);
    send(&mut h, sessions[0], gives_up(OFFLINE));
    send(&mut h, sessions[1], gives_up(OFFLINE));
    let turn = ask_brain(&mut h, "Eileen, stop agent three");
    h.step(control(turn, json!({ "job": { "name": "agent three" }, "action": "cancel" })));
    let ended = h.step(done(turn));
    h.hear(&ended);
    let told = format!("Flaky login tests failed: {NOT_REACHED}.");
    assert_eq!(told_from_now_on(&mut h), [told]);
}

/// The queue of lines is short, and the newest ones are kept.
#[test]
fn a_fan_out_that_fails_for_one_cause_takes_no_other_news_place() {
    let mut h = Harness::new();
    let (_, report) = start(&mut h, "general", "the report");
    send(&mut h, report, [worker_ready(), init()]);
    let (_, sessions) = at_work(&mut h, 4);
    h.step(Input::User(UserInput::SetMute(true)));
    send(&mut h, report, [finished()]);
    for session in sessions {
        send(&mut h, session, gives_up(OFFLINE));
    }
    h.step(Input::User(UserInput::SetMute(false)));
    let told = told_from_now_on(&mut h);
    let fan_out = format!("Flaky login tests failed: {NOT_REACHED}.");
    assert_eq!(told, ["The report is done. Claude says: Done.", &*fan_out]);
}

#[test]
fn after_a_call_a_failed_fan_out_counts_once_and_the_cause_is_said() {
    for (with, told) in [
        (vec![], format!("During the call, 1 job failed: {NOT_REACHED}.")),
        (
            vec![finished()],
            format!("During the call, 1 job completed and 1 job failed: {NOT_REACHED}."),
        ),
        (
            vec![no_answer(OFFLINE, None), failed()],
            format!("During the call, 2 jobs failed: {NOT_REACHED}."),
        ),
        (vec![WorkerEvent::Exited { code: None }], "During the call, 2 jobs failed.".to_owned()),
    ] {
        let mut h = Harness::new();
        let (_, report) = start(&mut h, "general", "the report");
        send(&mut h, report, [worker_ready(), init()]);
        let (_, sessions) = at_work(&mut h, 3);
        h.step(microphone(true));
        for event in with {
            send(&mut h, report, [event]);
        }
        for session in sessions {
            send(&mut h, session, gives_up(OFFLINE));
        }
        let shown = format!("Flaky login tests failed: {NOT_REACHED}.");
        assert_eq!(h.hud_line(), Some(&*shown), "during the call");
        h.step(microphone(false));
        assert_eq!(told_from_now_on(&mut h), [told]);
    }
}

/// The HUD said it during the call, and nobody may have looked.
#[test]
fn after_a_call_the_agents_that_failed_count_when_others_finished() {
    let done = "During the call, 1 job completed and";
    for (ends, told) in [
        ([OFFLINE, OFFLINE], format!("{done} 2 jobs failed: {NOT_REACHED}.")),
        ([OFFLINE, LIMIT], format!("{done} 2 jobs failed.")),
    ] {
        let mut h = Harness::new();
        let (_, sessions) = at_work(&mut h, 3);
        h.step(microphone(true));
        send(&mut h, sessions[0], [finished()]);
        for (session, cause) in sessions[1..].iter().zip(ends) {
            send(&mut h, *session, gives_up(cause));
        }
        h.step(microphone(false));
        assert_eq!(told_from_now_on(&mut h), [told]);
    }
}

/// A call can last for hours, and what it says after "During the call" names one cause at most.
#[test]
fn during_a_call_the_hud_has_each_cause_and_a_time_that_stays_true() {
    for (finishes, whole) in [
        (true, "Flaky login tests is done: 1 of 3 agents finished."),
        (false, "Flaky login tests failed: no agent finished."),
    ] {
        let mut h = Harness::new();
        let (_, sessions) = at_work(&mut h, 3);
        h.step(microphone(true));
        send(&mut h, sessions[0], [if finishes { finished() } else { failed() }]);
        for (session, cause) in sessions[1..].iter().zip([OFFLINE, LIMIT]) {
            send(&mut h, *session, gives_up(cause));
        }
        let shows = |why: &str| {
            format!("Agent two failed: {NOT_REACHED}. Agent three failed: {why}. {whole}")
        };
        assert_eq!(h.hud_line(), Some(&*shows(LIMIT_TOLD)));
        h.wait(HOUR_MS);
        h.step(Input::User(UserInput::SetMute(true)));
        assert_eq!(h.hud_line(), Some(&*shows("your Claude plan's limit was used up")));
    }
}

/// It stays there until the next question, which can be hours, and any input shows it anew.
#[test]
fn a_time_in_what_a_lookup_failed_for_stays_true_on_the_hud() {
    let (mut h, turn, lookup) = looked_up_unasked("Eileen, I like streams");
    let said = h.step(done(turn));
    h.hear(&said);
    send(&mut h, lookup, gives_up(LIMIT));
    let told = format!("I couldn't look up the streams: {LIMIT_TOLD}.");
    assert_eq!(hint(&h), Some(told.as_str()));
    h.wait(HOUR_MS);
    h.step(Input::User(UserInput::SetMute(true)));
    let over = "I couldn't look up the streams: your Claude plan's limit was used up.";
    assert_eq!(hint(&h), Some(over));
}

#[test]
fn a_lookup_nobody_asked_for_says_on_the_hud_alone_what_kept_it_from_looking() {
    let (mut h, turn, lookup) = looked_up_unasked("Eileen, I like streams");
    let said = h.step(done(turn));
    h.hear(&said);
    send(&mut h, lookup, gives_up(OFFLINE));
    assert!(told_from_now_on(&mut h).is_empty(), "nobody asked");
    let told = format!("I couldn't look up the streams: {NOT_REACHED}.");
    assert_eq!(hint(&h), Some(told.as_str()));
}
