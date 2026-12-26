use std::convert::Infallible;
use std::fmt::Write as _;
use std::time::Duration;

use eileen_contracts::bus::VoiceApproval;
use eileen_contracts::hud::{
    ContactItem, Corner, FirstRunChoice, FirstRunView, HeardLine, HudApproval, HudInput, HudLayout,
    HudLease, HudPanel, HudState, Indicators, MicState, MuteMark, RoutePanel,
};
use eileen_contracts::ids::{
    ApprovalId, CallId, JobId, Personal, RouteProposalId, TurnId, Untrusted, WallTime,
};
use eileen_contracts::jobs::Tier;
use eileen_contracts::learn::RouteKind;
use eileen_contracts::record::BlobRef;
use serde_json::json;

use super::{Click, Control, Does, MIN_SETTLE, means_the_same, settles_in};
use crate::draw::{Frame, Item, Rect};
use crate::layout::{Screen, Standing, layout};
use crate::pages::Pages;
use crate::protocol::samples::every_input;
use crate::protocol::{LineError, MAX_LINE_BYTES, decode_input, encode_state};
use crate::text::FixedWidth;

mod bypass;
mod every_order;
mod mic;
mod pages;
mod panels;

/// Every test's session, whose texts the stand-in for an engine measures.
type Session = super::Session<FixedWidth>;

/// A click on the "Muted" of [`muted`].
const UNMUTE: HudInput = HudInput::Unmute { epoch: 1 };

const DESKTOP: Screen = Screen { work_area: Rect { x: 0, y: 0, w: 1920, h: 1040 }, dpi_pct: 100 };

/// `ms` milliseconds after the process started.
const fn up(ms: u32) -> Duration {
    Duration::from_millis(ms as u64)
}

/// The wall clock then.
pub(crate) fn at(ms: u32) -> WallTime {
    WallTime(1_765_000_000_000_000 + i64::from(ms) * 1_000)
}

pub(crate) fn state() -> HudState {
    HudState {
        v: 1,
        layout: HudLayout {
            corner: Corner::TopRight,
            scale_pct: 100,
            opacity_pct: 90,
            show_transcript: true,
            high_contrast: false,
        },
        mic: MicState::Listening,
        mute: MuteMark::default(),
        conversation: None,
        heard: None,
        speaking: None,
        jobs: Vec::new(),
        approvals: Vec::new(),
        intent: None,
        input_lock: None,
        lease: None,
        watch: None,
        panel: None,
        hint: None,
        suggestions: Vec::new(),
        first_run: None,
        indicators: Indicators::default(),
    }
}

pub(crate) fn muted() -> HudState {
    muted_as(1)
}

/// The mic muted, by the mute with this number.
fn muted_as(epoch: u64) -> HudState {
    HudState { mic: MicState::Muted, mute: MuteMark { epoch, answers: None }, ..state() }
}

pub(crate) fn email() -> ApprovalId {
    "appr_01K8ZQ3V2X4Y5Z6A7B8C9D0E07".parse().unwrap()
}

fn delete() -> ApprovalId {
    "appr_01K8ZQ3V2X4Y5Z6A7B8C9D0E08".parse().unwrap()
}

/// A state with these questions open.
pub(crate) fn asking(ids: &[ApprovalId]) -> HudState {
    let question = |id: &ApprovalId| HudApproval {
        id: *id,
        summary: "Send the email to Sam".to_owned(),
        tier: Tier::Consequential,
        seconds_left_voice: Some(12),
        deadline: at(30_000),
        voice: VoiceApproval::ActionWord { word: "send".to_owned(), speaker_match_required: true },
    };
    HudState { approvals: ids.iter().map(question).collect(), ..state() }
}

fn with(panel: HudPanel) -> HudState {
    HudState { panel: Some(panel), ..state() }
}

fn confirm(id: u64, question: &str) -> HudState {
    let options = vec!["The report".to_owned(), "The invoice".to_owned()];
    with(HudPanel::Confirm { image: None, question: question.to_owned(), options, id })
}

fn error(id: u64, fix: &str) -> HudState {
    let (sentence, fix_label) = ("Resolve is not running.".to_owned(), Some(fix.to_owned()));
    with(HudPanel::Error { id, sentence, fix_label })
}

fn voices(id: u64, voices: [&str; 2]) -> HudState {
    let voices = voices.map(str::to_owned).into();
    with(HudPanel::VoicePicker { id, voices, samples: Vec::new() })
}

fn route_id() -> RouteProposalId {
    RouteProposalId::from_parts(8, 4)
}

fn server(publisher: &str) -> HudState {
    with(HudPanel::RouteProposal(RoutePanel {
        proposal: route_id(),
        app: "Resolve".to_owned(),
        kind: RouteKind::AppMcp,
        server: Untrusted::new("com.example/resolve-mcp".to_owned()),
        publisher: Some(publisher.to_owned()),
        from_app_vendor: false,
        verified: true,
        package: Some(Untrusted::new("resolve-mcp@1.2.0 (npm)".to_owned())),
        source_url: Untrusted::new("https://example.com".to_owned()),
        note: Untrusted::new(String::new()),
    }))
}

fn reply(text: &str) -> HudState {
    with(HudPanel::Markdown(Untrusted::new(text.to_owned())))
}

fn draft(text: &str, held_lines: &[u32]) -> HudState {
    with(HudPanel::DraftReview {
        skill: "open-report".parse().unwrap(),
        text: Untrusted::new(text.to_owned()),
        held_lines: held_lines.to_vec(),
    })
}

fn took_over(job: u64) -> HudState {
    let job = JobId::from_parts(job, 1);
    HudState { lease: Some(HudLease::TookOver { job }), ..state() }
}

fn not_for_eileen(words: &str) -> HudState {
    let heard = HeardLine {
        text: Personal::new(words.to_owned()),
        is_final: true,
        addressed: Some(false),
        turn: TurnId::from_parts(1, 1),
    };
    HudState { heard: Some(heard), ..state() }
}

/// The strip offers Back from the window that `show` brought forward.
fn shown(show: CallId) -> HudState {
    HudState { indicators: Indicators { go_back: Some(show), ..Indicators::default() }, ..state() }
}

/// The strip offers to save the last request as a test.
fn savable(turn: TurnId) -> HudState {
    let indicators = Indicators { save_test: Some(turn), ..Indicators::default() };
    HudState { indicators, ..state() }
}

fn first_run(ticked: bool) -> HudState {
    let choices = vec![FirstRunChoice::Tour, FirstRunChoice::Skip, FirstRunChoice::Surprise];
    let view =
        FirstRunView { choices, consent_own_voice: ticked, progress_pct: None, reveal: false };
    HudState { first_run: Some(view), ..state() }
}

/// A session on [`DESKTOP`] that has shown `state` since the process started.
fn showing(state: &HudState) -> Session {
    let mut session = Session::new(DESKTOP, MIN_SETTLE, FixedWidth);
    show(&mut session, state, 0);
    session
}

/// The core sends `state` at `ms`, and nothing is drawn yet.
fn say(session: &mut Session, state: &HudState, ms: u32) {
    session.state_line(&encode_state(state).unwrap(), up(ms), at(ms)).unwrap();
}

/// The windows draw what there is to draw, and the user sees it from `ms` on.
fn draws(session: &mut Session, ms: u32) {
    let Ok(()) = session.draw(|_| Ok::<_, Infallible>(up(ms)));
}

/// What there is to draw.
fn undrawn(session: &Session) -> Option<Frame> {
    let mut offered = None;
    let Ok(()) = session.clone().draw(|frame| {
        offered = Some(frame.clone());
        Ok::<_, Infallible>(up(0))
    });
    offered
}

/// The core sends `state` at `ms`, and it is drawn at once.
fn show(session: &mut Session, state: &HudState, ms: u32) {
    say(session, state, ms);
    draws(session, ms);
}

/// The frame that shows, or is to be drawn next.
fn frame(session: &Session) -> &Frame {
    session.frame.as_ref().unwrap()
}

/// The centre of the first control that sends `input` in that frame.
fn find(session: &Session, input: &HudInput) -> (i32, i32) {
    let rect = frame(session).strip.hits().find(|(_, sends)| *sends == input).unwrap().0;
    (rect.x + i32::try_from(rect.w / 2).unwrap(), rect.y + i32::try_from(rect.h / 2).unwrap())
}

/// A physical click at `ms`: what it sent, or `None` when it did not count.
fn click(session: &mut Session, (x, y): (i32, i32), ms: u32) -> Option<HudInput> {
    match session.click(x, y, true, up(ms), at(0)) {
        Click::Send(line) => {
            let line = decode_input(&line).unwrap();
            assert!(line.physical, "a physical click is sent as one");
            Some(line.input)
        }
        Click::Held => None,
        other @ (Click::Turned | Click::Nothing | Click::Refused(_)) => panic!("{other:?}"),
    }
}

/// What the strip says.
fn words(frame: &Frame) -> Vec<&str> {
    let texts = frame.strip.items.iter().filter_map(|item| {
        let Item::Text(text) = item else { return None };
        Some(text.content.as_str())
    });
    texts.collect()
}

/// The rules for each input, so a change to one is a diff to read.
#[test]
fn how_long_every_input_waits_and_whether_it_counts_while_out_of_date() {
    let mut table = String::new();
    for input in every_input() {
        let waits = settles_in(&input, MIN_SETTLE)
            .map_or_else(|| "at once".to_owned(), |wait| format!("after {} ms", wait.as_millis()));
        let names_all = means_the_same(&input, &state(), None);
        let out_of_date = if names_all { "" } else { ", never while the display is out of date" };
        writeln!(table, "{}: {waits}{out_of_date}", json!(input)).unwrap();
    }
    insta::assert_snapshot!(table);
}

#[test]
fn a_line_the_hud_cannot_read_leaves_the_last_state_marked_out_of_date() {
    let mut session = Session::new(DESKTOP, MIN_SETTLE, FixedWidth);
    assert_eq!(session.state_line(b"  \n", up(0), at(0)), Err(LineError::Blank));
    assert_eq!(undrawn(&session), None, "nothing to draw before the core sends a state");

    let open = HudState { approvals: asking(&[email()]).approvals, ..muted() };
    show(&mut session, &open, 0);
    let good = frame(&session).clone();
    assert_eq!(
        good,
        layout(&open, Standing::Latest, &DESKTOP, at(0), &FixedWidth, Pages::default())
    );
    assert!(words(&good).contains(&"Muted"));

    let refused = session.state_line(b"{\"v\":2}", up(100), at(100));
    assert_eq!(refused, Err(LineError::Version { found: 2 }));
    draws(&mut session, 100);
    let stale = words(frame(&session));
    assert!(stale.contains(&"Display out of date") && stale.contains(&"Send the email to Sam"));
    assert!(!stale.contains(&"Muted"), "the mic may be on by now");
    find(&session, &HudInput::Mute);

    show(&mut session, &open, 700);
    assert_eq!(words(frame(&session)), words(&good), "the next good line clears it");
}

#[test]
fn while_out_of_date_only_a_click_that_names_all_it_acts_on_counts() {
    let skill = || "open-report".parse().unwrap();
    let turn = TurnId::from_parts(1, 1);
    let call = CallId::from_parts(1, 1);
    let words = "coffee before the meeting";
    for (shows, input, names_all) in [
        (asking(&[email()]), HudInput::Approve(email()), true),
        (asking(&[email()]), HudInput::Deny(email()), true),
        (not_for_eileen(words), HudInput::RunHeardLine { turn }, true),
        (confirm(1, "Which file?"), HudInput::Answer { id: 1, option: 1 }, false),
        (confirm(1, "Which file?"), HudInput::DismissPanel, false),
        (draft("Open the report", &[]), HudInput::ApproveDraft { skill: skill() }, false),
        (
            draft("Open the report", &[1]),
            HudInput::ApproveSkillLine { skill: skill(), line: 1 },
            false,
        ),
        (error(1, "Open Resolve"), HudInput::Fix { error: 1 }, false),
        (server("com.example"), HudInput::AcceptRoute { proposal: route_id() }, false),
        (took_over(1), HudInput::ContinueDesktopJobs, false),
        (savable(turn), HudInput::SaveScenario { turn }, true),
        (shown(call), HudInput::Back { show: call }, true),
    ] {
        for drawn in [false, true] {
            let mut session = showing(&shows);
            session.state_line(b"{", up(900), at(900)).unwrap_err();
            if drawn {
                draws(&mut session, 900);
            }
            let place = find(&session, &input);
            let counts = click(&mut session, place, 2_000);
            assert_eq!(counts, names_all.then_some(input.clone()), "drawn: {drawn}");

            show(&mut session, &shows, 3_000);
            let counts = click(&mut session, place, 3_499);
            assert_eq!(counts.is_some(), names_all, "{input:?} settles again: {drawn}");
            assert_eq!(click(&mut session, place, 4_000), Some(input.clone()), "{drawn}");
        }
    }
}

#[test]
fn a_click_sends_what_it_hits_with_its_physical_flag() {
    let mut session = showing(&asking(&[email()]));
    let (x, y) = find(&session, &HudInput::Deny(email()));
    for (physical, ms) in [(true, 1_000), (false, 2_000)] {
        let Click::Send(line) = session.click(x, y, physical, up(ms), at(0)) else {
            panic!("not sent")
        };
        let line = decode_input(&line).unwrap();
        assert_eq!((line.input, line.physical), (HudInput::Deny(email()), physical));
    }
    assert_eq!(session.click(0, 0, true, up(3_000), at(0)), Click::Nothing, "no control there");
    let mut silent = Session::new(DESKTOP, MIN_SETTLE, FixedWidth);
    assert_eq!(silent.click(x, y, true, up(3_000), at(0)), Click::Nothing, "no state yet");
}

#[test]
fn a_double_click_on_allow_answers_one_question_and_not_the_one_that_takes_its_place() {
    let mut session = showing(&asking(&[email(), delete()]));
    let allow = find(&session, &HudInput::Approve(email()));
    assert_eq!(click(&mut session, allow, 1_000), Some(HudInput::Approve(email())));
    show(&mut session, &asking(&[delete()]), 1_020);
    assert_eq!(find(&session, &HudInput::Approve(delete())), allow, "the next one moved up");
    assert_eq!(click(&mut session, allow, 1_150), None);
    assert_eq!(click(&mut session, allow, 1_600), None, "450 ms after the last click");
    assert_eq!(click(&mut session, allow, 2_100), Some(HudInput::Approve(delete())));
}

#[test]
fn clicking_over_and_over_answers_one_question() {
    let mut session = showing(&asking(&[email(), delete()]));
    let allow = find(&session, &HudInput::Approve(email()));
    let mut answered = Vec::new();
    for ms in (1_000..10_000).step_by(300) {
        if let Some(input) = click(&mut session, allow, ms) {
            answered.push(input);
            show(&mut session, &asking(&[delete()]), ms + 10);
        }
    }
    assert_eq!(answered, [HudInput::Approve(email())]);
}

#[test]
fn a_program_s_clicks_wait_for_each_other_and_never_hold_back_the_user_s() {
    let mut session = showing(&HudState { approvals: asking(&[email()]).approvals, ..muted() });
    let allow = find(&session, &HudInput::Approve(email()));
    let mic = find(&session, &UNMUTE);
    let counts = |session: &mut Session, (x, y): (i32, i32), ms: u32| {
        matches!(session.click(x, y, false, up(ms), at(0)), Click::Send(_))
    };
    assert!(counts(&mut session, allow, 1_600));
    assert!(!counts(&mut session, allow, 1_900), "300 ms after the last");
    assert_eq!(click(&mut session, allow, 1_950), Some(HudInput::Approve(email())));
    assert!(!counts(&mut session, allow, 2_440), "490 ms after the user's");

    assert!(counts(&mut session, mic, 3_000), "sent, for the core to ignore");
    assert_eq!(click(&mut session, mic, 3_100), Some(UNMUTE));
}

#[test]
fn a_click_is_judged_by_what_was_on_screen_when_the_button_went_down() {
    let mut session = showing(&state());
    say(&mut session, &asking(&[email()]), 5_000);
    let (x, y) = find(&session, &HudInput::Approve(email()));
    assert_eq!(session.click(x, y, true, up(5_600), at(0)), Click::Nothing, "not drawn yet");
    draws(&mut session, 6_000);
    assert_eq!(click(&mut session, (x, y), 5_990), None, "the button went down on the desktop");
    assert_eq!(click(&mut session, (x, y), 6_499), None, "499 ms on screen");
    assert_eq!(click(&mut session, (x, y), 7_000), Some(HudInput::Approve(email())));

    // The first run's row pushes the question down, but the windows still show it where it was.
    let pushed = HudState { first_run: first_run(false).first_run, ..asking(&[email()]) };
    say(&mut session, &pushed, 8_000);
    assert_eq!(click(&mut session, (x, y), 8_010), Some(HudInput::Approve(email())));
    draws(&mut session, 9_000);
    let moved = find(&session, &HudInput::Approve(email()));
    assert_ne!(moved, (x, y));
    assert_eq!(click(&mut session, moved, 9_499), None);
    assert_eq!(click(&mut session, moved, 10_000), Some(HudInput::Approve(email())));

    say(&mut session, &state(), 11_000);
    assert_eq!(click(&mut session, moved, 11_010), None, "the question is gone, drawn or not");
}

#[test]
fn a_click_told_of_late_does_not_shorten_the_wait_after_a_later_one() {
    for physical in [true, false] {
        let mut session = showing(&asking(&[email()]));
        let (x, y) = find(&session, &HudInput::Approve(email()));
        for (ms, counts) in [(2_000, true), (1_000, false), (2_400, false), (2_900, true)] {
            let sent = matches!(session.click(x, y, physical, up(ms), at(0)), Click::Send(_));
            assert_eq!(sent, counts, "at {ms} ms, physical: {physical}");
        }
    }
}

#[test]
fn a_clock_that_goes_back_makes_no_control_look_older() {
    let mut session = showing(&state());
    show(&mut session, &muted(), 5_000);
    show(&mut session, &asking(&[email()]), 1_000);
    let allow = find(&session, &HudInput::Approve(email()));
    assert_eq!(click(&mut session, allow, 5_100), None);
    assert_eq!(click(&mut session, allow, 5_600), Some(HudInput::Approve(email())));
}

#[test]
fn a_frame_is_offered_until_it_is_drawn_and_again_only_when_it_changes() {
    let mut session = Session::new(DESKTOP, MIN_SETTLE, FixedWidth);
    session.tick(at(0));
    session.move_to(DESKTOP, at(0));
    draws(&mut session, 0);
    assert_eq!(undrawn(&session), None, "nothing until the core sends a state");
    say(&mut session, &asking(&[email()]), 0);
    let first = undrawn(&session).unwrap();
    assert_eq!(session.draw(|frame| Err(frame.clone())), Err(first.clone()), "it fails");
    session.tick(at(200));
    assert_eq!(undrawn(&session), Some(first), "so it is offered again");
    draws(&mut session, 200);
    assert_eq!(undrawn(&session), None);
    session.tick(at(300));
    say(&mut session, &asking(&[email()]), 400);
    assert_eq!(undrawn(&session), None, "the same second");
    session.tick(at(1_000));
    assert!(undrawn(&session).is_some(), "a second later");
    draws(&mut session, 1_000);

    let same = session.frame.clone();
    session.move_to(DESKTOP, at(1_000));
    assert_eq!(undrawn(&session), same, "the windows may have moved with the monitor");
    draws(&mut session, 1_000);

    let laptop = Screen { work_area: Rect { x: 1920, y: 0, w: 2880, h: 1560 }, dpi_pct: 150 };
    session.move_to(laptop, at(1_000));
    assert!(undrawn(&session).unwrap().strip.bounds.x >= 1920, "another monitor");
    draws(&mut session, 1_100);

    session.hide(true, at(5_000));
    session.tick(at(6_000));
    assert_eq!(undrawn(&session), None, "nothing to draw while hidden");
    session.hide(false, at(7_000));
    assert!(undrawn(&session).is_some());
}

#[test]
fn a_drawing_that_fails_makes_every_control_new() {
    let open = HudState { approvals: asking(&[email()]).approvals, ..muted() };
    let mut session = showing(&open);
    let allow = find(&session, &HudInput::Approve(email()));
    let mic = find(&session, &UNMUTE);
    session.tick(at(2_000));
    assert_eq!(session.draw(|_| Err("the device is lost")), Err("the device is lost"));
    assert_eq!(click(&mut session, allow, 2_100), None, "nobody knows what is there now");
    assert_eq!(click(&mut session, mic, 2_700), Some(HudInput::Mute));
    draws(&mut session, 3_000);
    assert_eq!(click(&mut session, allow, 3_499), None);
    assert_eq!(click(&mut session, mic, 3_999), Some(HudInput::Mute));
    assert_eq!(click(&mut session, allow, 4_500), Some(HudInput::Approve(email())));
}

#[test]
fn a_countdown_does_not_hold_a_button_back_and_a_move_does() {
    let mut session = showing(&asking(&[email()]));
    let allow = find(&session, &HudInput::Approve(email()));
    session.tick(at(1_900));
    draws(&mut session, 1_900);
    show(&mut session, &HudState { approvals: asking(&[email()]).approvals, ..muted() }, 1_950);
    assert_eq!(click(&mut session, allow, 2_000), Some(HudInput::Approve(email())));

    let pushed = HudState { first_run: first_run(false).first_run, ..asking(&[email()]) };
    show(&mut session, &pushed, 3_000);
    let moved = find(&session, &HudInput::Approve(email()));
    assert_ne!(moved, allow, "the first run's row pushed it down");
    assert_eq!(click(&mut session, moved, 3_400), None);
    assert_eq!(click(&mut session, moved, 4_000), Some(HudInput::Approve(email())));
}

#[test]
fn a_question_comes_back_as_a_new_one_after_the_hud_was_hidden() {
    let mut session = showing(&asking(&[email()]));
    let (x, y) = find(&session, &HudInput::Approve(email()));
    session.hide(false, at(0));
    assert_eq!(undrawn(&session), None, "it was not hidden");
    assert_eq!(click(&mut session, (x, y), 1_000), Some(HudInput::Approve(email())));
    session.hide(true, at(4_000));
    assert_eq!(session.click(x, y, true, up(5_000), at(0)), Click::Nothing);
    session.hide(false, at(8_000));
    draws(&mut session, 9_000);
    assert_eq!(click(&mut session, (x, y), 9_300), None);
    assert_eq!(click(&mut session, (x, y), 9_900), Some(HudInput::Approve(email())));
}

#[test]
fn a_slower_double_click_setting_holds_clicks_longer_and_a_faster_one_no_shorter() {
    let open = HudState { approvals: asking(&[email()]).approvals, ..muted() };
    for (double_click, wait, listens) in
        [(200, 500, 1_000), (900, 900, 1_000), (3_000, 3_000, 3_000)]
    {
        for (input, counts_at, before) in
            [(HudInput::Approve(email()), wait, None), (UNMUTE, listens, Some(HudInput::Mute))]
        {
            let mut early = Session::new(DESKTOP, up(double_click), FixedWidth);
            show(&mut early, &open, 0);
            let place = find(&early, &input);
            let mut late = early.clone();
            assert_eq!(click(&mut early, place, counts_at - 1), before, "{double_click} ms");
            assert_eq!(click(&mut late, place, counts_at), Some(input.clone()), "{double_click}");

            let mut again = late.clone();
            let next = counts_at + wait;
            assert_eq!(click(&mut again, place, next - 1), before, "{double_click} ms apart");
            assert_eq!(click(&mut late, place, next), Some(input), "{double_click} ms apart");
        }
    }
}

#[test]
fn a_click_meant_for_what_a_control_said_before_does_not_count() {
    let sheet = |labels: [&str; 2]| {
        let image = BlobRef::from_digest([1; 32]);
        let items = labels.map(|label| ContactItem { image: image.clone(), label: label.into() });
        with(HudPanel::ContactSheet { items: items.into(), id: 1 })
    };
    let asks = |summary: &str, tier: Tier| {
        let mut asks = asking(&[email()]);
        asks.approvals[0].summary = summary.to_owned();
        asks.approvals[0].tier = tier;
        asks
    };
    let skill = || "open-report".parse().unwrap();
    let accept = || HudInput::AcceptRoute { proposal: route_id() };
    let first = HudInput::Answer { id: 1, option: 0 };
    let send = asks("Send the email to Sam", Tier::Consequential);
    for (input, seen, now) in vec![
        (
            HudInput::Approve(email()),
            send.clone(),
            asks("Send the email to all", Tier::Consequential),
        ),
        (HudInput::Deny(email()), send, asks("Send the email to Sam", Tier::Reversible)),
        (
            HudInput::ApproveDraft { skill: skill() },
            draft("Open the report", &[]),
            draft("Send the report", &[]),
        ),
        (
            HudInput::ApproveSkillLine { skill: skill(), line: 1 },
            draft("Open the report", &[1]),
            draft("Send the report", &[1]),
        ),
        (first.clone(), confirm(1, "Which file?"), confirm(1, "Delete which file?")),
        (first.clone(), sheet(["face", "hand"]), sheet(["hand", "face"])),
        (first, voices(1, ["Yours", "Ada"]), voices(1, ["Ada", "Yours"])),
        (accept(), server("com.example"), server("com.exampel")),
        (HudInput::Fix { error: 1 }, error(1, "Open Resolve"), error(1, "Close Resolve")),
        (HudInput::ContinueDesktopJobs, took_over(1), took_over(2)),
        (
            HudInput::RunHeardLine { turn: TurnId::from_parts(1, 1) },
            not_for_eileen("coffee at ten"),
            not_for_eileen("coffee at two"),
        ),
    ] {
        for drawn in [false, true] {
            let mut session = showing(&seen);
            let button = find(&session, &input);
            show(&mut session, &seen, 900);
            assert_eq!(click(&mut session, button, 1_000), Some(input.clone()), "as it was");
            say(&mut session, &now, 2_000);
            if drawn {
                draws(&mut session, 2_000);
            }
            assert_eq!(find(&session, &input), button, "nothing moves");
            assert_eq!(click(&mut session, button, 2_100), None, "{seen:?} then {now:?}");
            draws(&mut session, 2_200);
            assert_eq!(click(&mut session, button, 2_800), Some(input.clone()), "settled");
        }
    }
}

#[test]
fn a_change_the_user_could_not_see_makes_a_control_new_all_the_same() {
    // The draft's held line is the same, and what changed is on its last page.
    let long = |last: &str| draft(&format!("Open it\n{}{last}", "and wait\n".repeat(300)), &[1]);
    let input = HudInput::ApproveSkillLine { skill: "open-report".parse().unwrap(), line: 1 };
    let mut session = showing(&long("then close it"));
    let seen = frame(&session).clone();
    let button = find(&session, &input);
    say(&mut session, &long("then start it"), 1_000);
    assert_eq!(frame(&session), &seen, "it looks the same");
    assert!(undrawn(&session).is_some(), "it is drawn again all the same");
    draws(&mut session, 1_000);
    assert_eq!(click(&mut session, button, 1_100), None);
    assert_eq!(click(&mut session, button, 1_700), Some(input));
}

#[test]
fn a_double_click_on_a_setting_changes_one() {
    let mut others = 0;
    let corners = [Corner::TopLeft, Corner::TopRight, Corner::BottomLeft, Corner::BottomRight];
    for (corner, scale_pct) in corners.into_iter().flat_map(|c| [75, 100, 150, 200].map(|s| (c, s)))
    {
        let mut open = with(HudPanel::CommonSettings);
        (open.layout.corner, open.layout.scale_pct) = (corner, scale_pct);
        let shown = showing(&open);
        for (_, input) in frame(&shown).strip.hits() {
            let HudInput::SetSetting { key, value } = input else { continue };
            let mut layout = json!(open.layout);
            layout[key.strip_prefix("hud.").unwrap()] = value.get().clone();
            let layout = serde_json::from_value(layout).unwrap();
            let changed = HudState { layout, ..open.clone() };

            let mut session = shown.clone();
            let (x, y) = find(&session, input);
            assert_eq!(click(&mut session, (x, y), 1_000), Some(input.clone()));
            show(&mut session, &changed, 1_050);
            // The panel moves and changes size with the HUD, so another choice can be there now.
            let second = session.click(x, y, true, up(1_200), at(0));
            assert!(matches!(second, Click::Held | Click::Nothing), "{input:?}, then {second:?}");
            others += usize::from(second == Click::Held);
        }
    }
    assert!(others > 0, "a control comes under the pointer after a click on another");
}

#[test]
fn save_a_test_names_the_request_aimed_at_and_a_double_click_saves_once() {
    let [first, second] = [1, 2].map(|turn| TurnId::from_parts(turn, 0));
    let save = |turn| HudInput::SaveScenario { turn };
    let mut session = showing(&savable(first));
    let button = find(&session, &save(first));
    assert_eq!(click(&mut session, button, 1_000), Some(save(first)));
    assert_eq!(click(&mut session, button, 1_200), None, "the second click of a double click");

    say(&mut session, &savable(second), 5_000);
    assert_eq!(click(&mut session, button, 5_010), Some(save(first)), "the one still on screen");
    draws(&mut session, 5_020);
    assert_eq!(find(&session, &save(second)), button, "the button stays where it was");
    assert_eq!(click(&mut session, button, 5_519), None, "aimed while it still meant the first");
    assert_eq!(click(&mut session, button, 6_100), Some(save(second)));
}

#[test]
fn a_click_on_back_never_takes_back_a_later_show() {
    let [first, second] = [1, 2].map(|call| CallId::from_parts(call, 0));
    let back = |show| HudInput::Back { show };
    let mut session = showing(&shown(first));
    let button = find(&session, &back(first));
    // The user moves to another window, and then Eileen brings a second one forward.
    say(&mut session, &state(), 5_000);
    say(&mut session, &shown(second), 5_010);
    assert_eq!(click(&mut session, button, 5_015), Some(back(first)), "the one still on screen");
    draws(&mut session, 5_020);
    assert_eq!(find(&session, &back(second)), button, "in the same place");
    assert_eq!(click(&mut session, button, 5_519), None, "aimed at the first");
    assert_eq!(click(&mut session, button, 6_100), Some(back(second)));
}

#[test]
fn a_double_click_on_an_answer_does_not_go_back() {
    let back = HudInput::Back { show: CallId::from_parts(1, 0) };
    for answer in [HudInput::Approve(email()), HudInput::Deny(email())] {
        // In a bottom corner Back comes down to where the question had its buttons.
        let [asks, answered] = [asking(&[email()]), state()].map(|mut state| {
            state.layout.corner = Corner::BottomRight;
            state.indicators.go_back = Some(CallId::from_parts(1, 0));
            state
        });
        let mut session = showing(&asks);
        let place = find(&session, &answer);
        assert_eq!(click(&mut session, place, 1_000), Some(answer));
        show(&mut session, &answered, 1_050);
        assert_eq!(click(&mut session, place, 1_200), None);
        let later = click(&mut session, place, 1_800);
        assert_eq!(later.as_ref(), Some(&back), "it is there now");
    }
}

#[test]
fn ticking_the_consent_box_waits_and_emptying_it_does_not() {
    let [tick, clear] = [true, false].map(|ticked| HudInput::ConsentOwnVoice { ticked });
    let mut session = showing(&first_run(false));
    let the_box = find(&session, &tick);
    assert_eq!(click(&mut session, the_box, 400), None);
    assert_eq!(click(&mut session, the_box, 1_000), Some(tick));
    show(&mut session, &first_run(true), 1_010);
    assert_eq!(click(&mut session, the_box, 1_020), Some(clear));
}

#[test]
fn an_input_too_long_for_one_line_is_refused_not_sent() {
    let mut session = showing(&state());
    let path = Personal::new("C:\\".to_owned() + &"a".repeat(MAX_LINE_BYTES));
    let rect = Rect { x: 10, y: 10, w: 10, h: 10 };
    let input = HudInput::DropFile { path };
    let does = Does::Send(input);
    session.controls.push(Control { rect, does, since: up(0), still: true });
    let refused = session.click(12, 12, true, up(1_000), at(0));
    assert!(matches!(refused, Click::Refused(LineError::TooLong { .. })), "{refused:?}");
}

#[test]
fn a_restarted_hud_draws_the_same_frame_once_the_core_resends() {
    let busy = HudState { first_run: first_run(true).first_run, ..asking(&[email()]) };
    let before = showing(&busy);
    let mut after = Session::new(DESKTOP, MIN_SETTLE, FixedWidth);
    say(&mut after, &busy, 0);
    assert_eq!(undrawn(&after).as_ref(), Some(frame(&before)));
}
