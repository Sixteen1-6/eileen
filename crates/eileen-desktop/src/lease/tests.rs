//! Tests of the foreground lease: how it opens, the hands that come off and the hands that take
//! the screen back, its time, and how the screen comes back.

use std::time::Duration;

use eileen_contracts::bus::BusEvent;
use eileen_contracts::desktop::{Point, PresentationState, WindowRef};
use eileen_contracts::ids::{JobId, MonoTime};
use eileen_contracts::jobs::Route;
use proptest::prelude::*;

use super::{
    COUNTDOWN, Conditions, EndReason, HAND_BACK_LINE, HandBack, Hands, LONGEST, Lease,
    LeaseRequest, Line, NotNow, Opening, REFUSED_LINE, SHORTEST, Screen, Sound, Step,
    duration_words,
};

const HOME: Screen = screen(10, 1, 10);
const WORK: Screen = screen(400, 2, 20);

const fn screen(x: i32, hwnd: i64, pid: u32) -> Screen {
    Screen { cursor: Point { x, y: 20 }, front: Some(WindowRef { hwnd, pid }) }
}

const fn at(seconds: u64) -> MonoTime {
    MonoTime(seconds * 1_000_000_000)
}

/// Hands that last did something at this second.
const fn off_since(seconds: u64) -> Hands {
    Hands { last_input: at(seconds), is_held: false }
}

fn request(estimate_s: u64) -> LeaseRequest {
    LeaseRequest {
        job: JobId::from_parts(1, 2),
        route: Route::CLAUDE,
        estimate: Duration::from_secs(estimate_s),
        last_end: None,
    }
}

const fn conditions(hands: Hands) -> Conditions {
    Conditions {
        hands,
        idle_needed: Duration::from_secs(5),
        call: Some(false),
        presentation: Some(PresentationState::Normal),
    }
}

/// A lease that opens at 100 when the user has been away since 50: its first event can go at 103.
fn announced(estimate_s: u64) -> Lease {
    Lease::open(at(100), request(estimate_s), conditions(off_since(50))).unwrap().0
}

/// A lease that opens at 100 with a question, because the user did something at 99.
fn asked(estimate_s: u64) -> Lease {
    Lease::open(at(100), request(estimate_s), conditions(off_since(99))).unwrap().0
}

fn shown(seconds_left: u16) -> BusEvent {
    BusEvent::ForegroundLease { job: request(0).job, seconds_left }
}

fn took_over() -> BusEvent {
    BusEvent::UserTookOver { job: request(0).job }
}

#[test]
fn a_user_who_is_away_is_told_and_one_who_is_there_is_asked() {
    let open = |request, conditions| Lease::open(at(100), request, conditions).unwrap().1;
    let line = |text: &str, sound| Line { text: text.to_owned(), sound };
    let told = |sound| {
        let text = "Claude is using the screen for about a minute; move the mouse to stop.";
        Opening::Announce(line(text, sound))
    };
    let asked = |sound| Opening::Ask(line("May Claude use the screen for about a minute?", sound));
    let (away, there) = (conditions(off_since(95)), conditions(off_since(96)));
    assert_eq!(open(request(60), away), told(Sound::Spoken), "for five seconds");
    assert_eq!(open(request(60), there), asked(Sound::Spoken));
    let holding = conditions(Hands { is_held: true, ..off_since(50) });
    assert_eq!(open(request(60), holding), asked(Sound::Spoken), "a drag that rests");
    for call in [Some(true), None] {
        assert_eq!(open(request(60), Conditions { call, ..away }), told(Sound::Silent));
        assert_eq!(open(request(60), Conditions { call, ..there }), asked(Sound::Silent));
    }
    // Still hands do not mean that nobody is there.
    for presentation in [
        Some(PresentationState::Busy),
        Some(PresentationState::FullScreen),
        Some(PresentationState::Presentation),
        Some(PresentationState::Recording),
        None,
    ] {
        let watching = Conditions { presentation, ..away };
        assert_eq!(open(request(60), watching), asked(Sound::Spoken), "{presentation:?}");
    }
    let quiet = Conditions { presentation: Some(PresentationState::QuietHours), ..away };
    assert_eq!(open(request(60), quiet), told(Sound::Spoken), "the core keeps quiet hours");

    let codex = LeaseRequest { route: Route::CODEX, ..request(10) };
    let text = "May Codex use the screen for a few seconds?";
    assert_eq!(open(codex, there), Opening::Ask(line(text, Sound::Spoken)));
}

#[test]
fn nobody_is_asked_again_after_a_no_or_while_they_work() {
    let (away, there) = (conditions(off_since(50)), conditions(off_since(99)));
    let open = |last_end, conditions| {
        let request = LeaseRequest { last_end, ..request(60) };
        Lease::open(at(100), request, conditions).map(|(_, opening)| opening)
    };
    assert_eq!(open(Some(EndReason::Denied), there), Err(NotNow::Refused));
    assert_eq!(open(Some(EndReason::Denied), away), Err(NotNow::Refused), "not even then");
    assert_eq!(open(Some(EndReason::TakenOver), there), Err(NotNow::TakenOver));
    assert_eq!(open(Some(EndReason::TakenOver), away), Err(NotNow::TakenOver));
    assert_eq!(open(Some(EndReason::Unanswered), there), Err(NotNow::Busy));
    assert!(matches!(open(Some(EndReason::Unanswered), away), Ok(Opening::Announce(_))));
    for last_end in [
        None,
        Some(EndReason::Done),
        Some(EndReason::Expired),
        Some(EndReason::FocusMoved),
        Some(EndReason::ForegroundRefused),
    ] {
        assert!(matches!(open(last_end, there), Ok(Opening::Ask(_))), "{last_end:?}");
    }
}

#[test]
fn an_estimate_is_said_in_round_words() {
    for (seconds, words) in [
        (0, "a few seconds"),
        (19, "a few seconds"),
        (20, "about 30 seconds"),
        (44, "about 30 seconds"),
        (45, "about a minute"),
        (89, "about a minute"),
        (90, "about 2 minutes"),
        (149, "about 2 minutes"),
        (150, "about 3 minutes"),
        (600, "about 10 minutes"),
    ] {
        assert_eq!(duration_words(Duration::from_secs(seconds)), words, "{seconds}");
    }
    let (_, opening) = Lease::open(at(100), request(36_000), conditions(off_since(99))).unwrap();
    let text = "May Claude use the screen for about 10 minutes?".to_owned();
    let not_ten_hours = Opening::Ask(Line { text, sound: Sound::Spoken });
    assert_eq!(opening, not_ten_hours);
}

#[test]
fn an_announced_lease_counts_down_and_has_its_estimate() {
    let away = off_since(50);
    let mut lease = announced(60);
    assert_eq!(lease.poll(at(100), away), Step::Wait(at(103)));
    assert_eq!(lease.hud(at(100)), Some(shown(3)));
    assert!(!lease.granted(at(101), away), "nobody was asked");
    assert_eq!(lease.poll(at(103), away), Step::Go(at(163)));
    assert_eq!(lease.hud(at(103)), Some(shown(60)));
    assert_eq!(
        lease.hud(MonoTime(at(104).0 - 1)),
        Some(shown(60)),
        "a second that has begun counts"
    );
    assert_eq!(lease.poll(at(162), away), Step::Go(at(163)), "the time to ask again");
    assert_eq!(lease.poll(at(163), away), Step::Ended(EndReason::Expired));
    assert_eq!(lease.hud(at(163)), None);
    assert!(!lease.end(EndReason::Done), "it is over already");
    assert_eq!(lease.poll(at(164), away), Step::Ended(EndReason::Expired));

    let mut long = announced(u64::MAX);
    assert_eq!(long.poll(at(103), away), Step::Go(at(703)), "ten minutes at most");
    assert_eq!(long.hud(at(103)), Some(shown(600)));
    let mut short = announced(0);
    assert_eq!(short.poll(at(107), away), Step::Go(at(108)), "five seconds at least");
    assert_eq!(short.poll(at(108), away), Step::Ended(EndReason::Expired));
}

#[test]
fn a_question_stays_open_for_half_a_minute() {
    let hands = off_since(99);
    let mut lease = asked(60);
    assert_eq!(lease.poll(at(100), hands), Step::Wait(at(130)));
    assert_eq!(lease.hud(at(100)), None);
    assert_eq!(lease.poll(at(129), off_since(129)), Step::Wait(at(130)), "they go on working");
    assert_eq!(lease.poll(at(130), hands), Step::Ended(EndReason::Unanswered));
    assert!(!lease.granted(at(131), hands));

    let mut late = asked(60);
    assert!(!late.granted(at(130), hands), "too late, though nobody has looked since");
    assert_eq!(late.poll(at(130), hands), Step::Ended(EndReason::Unanswered));

    let mut refused = asked(60);
    assert!(refused.end(EndReason::Denied));
    assert!(!refused.granted(at(110), hands));
    assert_eq!(refused.poll(at(110), hands), Step::Ended(EndReason::Denied));
    assert_eq!(refused.hand_back(HOME, Some(false), false), None, "it never had the screen");
}

#[test]
fn after_a_yes_the_first_event_waits_for_the_hands_to_come_off() {
    let mut said = asked(60);
    assert!(said.granted(at(110), off_since(99)));
    assert!(!said.granted(at(110), off_since(99)), "once is enough");
    let go = Step::Go(at(170));
    assert_eq!(said.poll(at(110), off_since(99)), go, "their hands were off already");
    assert_eq!(said.hud(at(110)), Some(shown(60)));

    // They click it at 110, and their hand leaves the mouse until 112.
    let mut clicked = asked(60);
    assert!(clicked.granted(at(110), off_since(110)));
    assert_eq!(clicked.poll(at(110), off_since(110)), Step::Wait(at(113)));
    assert_eq!(clicked.hud(at(110)), Some(shown(3)));
    assert_eq!(clicked.poll(at(112), off_since(112)), Step::Wait(at(115)));
    let holding = Hands { is_held: true, ..off_since(112) };
    assert_eq!(clicked.poll(at(114), holding), Step::Wait(at(117)));
    assert_eq!(clicked.poll(at(117), off_since(112)), Step::Go(at(177)), "its time begins there");
    assert_eq!(clicked.poll(at(177), off_since(112)), Step::Ended(EndReason::Expired));

    // Their hand was on a key until 105 at least, though they pressed it long before.
    let holding = Hands { is_held: true, ..off_since(99) };
    let mut held = asked(60);
    assert_eq!(held.poll(at(105), holding), Step::Wait(at(130)));
    assert!(held.granted(at(106), off_since(99)));
    assert_eq!(held.poll(at(106), off_since(99)), Step::Wait(at(108)));
    let (mut held, _) = Lease::open(at(100), request(60), conditions(holding)).unwrap();
    assert!(held.granted(at(101), off_since(99)));
    assert_eq!(held.poll(at(101), off_since(99)), Step::Wait(at(103)), "held when it opened");

    // They go on working.
    let mut busy = asked(60);
    assert!(busy.granted(at(110), off_since(109)));
    for second in 110..140 {
        assert_eq!(busy.poll(at(second), off_since(second)), Step::Wait(at(second + 3)));
    }
    assert_eq!(busy.poll(at(140), off_since(139)), Step::Paused, "for half a minute");
    assert_eq!(busy.hud(at(140)), Some(took_over()));
    assert_eq!(busy.hand_back(HOME, Some(false), false), None);
}

#[test]
fn the_users_hands_pause_the_job_until_they_say_continue() {
    let mut lease = announced(60);
    assert_eq!(lease.poll(at(101), off_since(50)), Step::Wait(at(103)), "from before the lease");
    assert_eq!(lease.poll(at(101), off_since(101)), Step::Paused, "during the countdown");
    assert_eq!(lease.hud(at(101)), Some(took_over()));
    assert_eq!(lease.poll(at(900), off_since(101)), Step::Paused, "it does not go on by itself");
    assert!(lease.granted(at(900), off_since(101)));
    assert_eq!(lease.poll(at(900), off_since(101)), Step::Go(at(960)));

    // At 120, when it had 43 seconds left. That it is reported late changes nothing.
    for reported in [120, 150, 200] {
        let mut lease = announced(60);
        assert_eq!(lease.poll(at(103), off_since(50)), Step::Go(at(163)));
        assert_eq!(lease.poll(at(reported), off_since(120)), Step::Paused);
        assert!(lease.granted(at(reported), off_since(120)));
        let next = reported.max(125);
        if reported == 120 {
            assert_eq!(lease.poll(at(120), off_since(120)), Step::Wait(at(next)), "\"continue\"");
        }
        assert_eq!(lease.poll(at(next), off_since(120)), Step::Go(at(next + 43)));
    }

    let mut lease = announced(60);
    let holding = Hands { is_held: true, ..off_since(50) };
    assert_eq!(lease.poll(at(110), holding), Step::Paused, "a key that is held");

    let mut over = announced(60);
    assert_eq!(over.poll(at(103), off_since(50)), Step::Go(at(163)));
    over.used(HOME, WORK);
    let ended = Step::Ended(EndReason::Expired);
    assert_eq!(over.poll(at(170), off_since(165)), ended, "their screen since 163");
    assert_eq!(over.hand_back(WORK, Some(false), false), None, "they use it already");
}

#[test]
fn a_job_that_gives_a_paused_lease_up_gets_no_other_before_continue() {
    let ended = |reason| {
        let mut lease = announced(60);
        assert_eq!(lease.poll(at(120), off_since(120)), Step::Paused);
        assert!(lease.end(reason));
        lease.poll(at(121), off_since(120))
    };
    for reason in [EndReason::Done, EndReason::FocusMoved, EndReason::ForegroundRefused] {
        assert_eq!(ended(reason), Step::Ended(EndReason::TakenOver), "{reason:?}");
    }
    assert_eq!(ended(EndReason::Denied), Step::Ended(EndReason::Denied), "\"stop\"");
}

#[test]
fn the_screen_comes_back_as_it_was() {
    // A lease that moved the cursor and brought a window to the front, and ends for this reason.
    let ended = |reason| {
        let mut lease = announced(60);
        assert_eq!(lease.poll(at(103), off_since(50)), Step::Go(at(163)));
        lease.used(HOME, screen(10, 2, 20));
        lease.used(screen(10, 2, 20), screen(200, 2, 20));
        lease.used(screen(200, 2, 20), WORK);
        assert_eq!(lease.hand_back(WORK, Some(false), false), None, "it goes on");
        assert!(lease.end(reason));
        lease
    };
    let line = |text: &str, sound| Line { text: text.to_owned(), sound };
    let spoken = line(HAND_BACK_LINE, Sound::Spoken);
    let back = HandBack { front: HOME.front, cursor: Some(HOME.cursor), line: spoken };
    let done = ended(EndReason::Done);
    assert_eq!(done.hand_back(WORK, Some(false), false), Some(back.clone()));
    for (call, is_talking, sound) in [
        (Some(false), true, Sound::Earcon),
        (Some(true), true, Sound::Silent),
        (Some(true), false, Sound::Silent),
        (None, false, Sound::Silent),
    ] {
        let quiet = HandBack { line: line(HAND_BACK_LINE, sound), ..back.clone() };
        assert_eq!(done.hand_back(WORK, call, is_talking), Some(quiet));
    }

    let from = |now| done.hand_back(now, Some(false), false).unwrap();
    let front_from = |front| from(Screen { front, ..WORK }).front;
    assert_eq!(front_from(Some(WindowRef { hwnd: 3, pid: 20 })), HOME.front, "a dialog of its");
    assert_eq!(front_from(Some(WindowRef { hwnd: 2, pid: 30 })), None, "someone else's stays");
    assert_eq!(front_from(None), HOME.front, "it closed its window");
    assert_eq!(from(Screen { cursor: Point { x: 400, y: 21 }, ..WORK }).cursor, None);
    assert_eq!(from(Screen { cursor: Point { x: 400, y: 21 }, ..WORK }).front, HOME.front);

    // From one window of an app to another, which the user closed.
    let mut lease = announced(60);
    lease.used(screen(10, 1, 20), WORK);
    assert!(lease.end(EndReason::Done));
    let front = lease.hand_back(screen(400, 1, 20), Some(false), false).unwrap().front;
    assert_eq!(front, None, "it is in front already");

    let refused = line(REFUSED_LINE, Sound::Spoken);
    let mut lease = announced(60);
    assert!(lease.end(EndReason::ForegroundRefused));
    let nothing = HandBack { front: None, cursor: None, line: refused.clone() };
    assert_eq!(lease.hand_back(HOME, Some(false), false), Some(nothing), "before any event");
    let later = ended(EndReason::ForegroundRefused).hand_back(WORK, Some(false), false);
    assert_eq!(later, Some(HandBack { line: refused, ..back }));

    let mut unused = announced(60);
    assert!(unused.end(EndReason::Done));
    assert_eq!(unused.hand_back(HOME, Some(false), false), None);
}

#[test]
fn nothing_is_moved_once_the_user_took_over() {
    let mut lease = announced(60);
    assert_eq!(lease.poll(at(103), off_since(50)), Step::Go(at(163)));
    lease.used(HOME, WORK);
    // They press the mouse where it is.
    let holding = Hands { is_held: true, ..off_since(104) };
    assert_eq!(lease.poll(at(104), holding), Step::Paused);
    assert_eq!(lease.hand_back(WORK, Some(false), false), None);
    let mut over = lease.clone();
    assert!(over.end(EndReason::Done), "the job ends while the user has the screen");
    assert_eq!(over.hand_back(WORK, Some(false), false), None);

    // After "continue" it is as the user left it then that the screen comes back.
    assert!(lease.granted(at(200), off_since(104)));
    assert_eq!(lease.poll(at(200), off_since(104)), Step::Go(at(259)));
    let mut unused = lease.clone();
    assert!(unused.end(EndReason::Done));
    assert_eq!(unused.hand_back(WORK, Some(false), false), None);
    let theirs = screen(77, 5, 50);
    lease.used(theirs, WORK);
    assert!(lease.end(EndReason::Done));
    let line = Line { text: HAND_BACK_LINE.to_owned(), sound: Sound::Spoken };
    let back = HandBack { front: theirs.front, cursor: Some(theirs.cursor), line };
    assert_eq!(lease.hand_back(WORK, Some(false), false), Some(back));
}

#[derive(Debug, Clone, Copy)]
enum Act {
    Nothing,
    Touch,
    Yes,
    End,
}

fn any_act() -> impl Strategy<Value = Act> {
    prop_oneof![
        6 => Just(Act::Nothing),
        2 => Just(Act::Touch),
        2 => Just(Act::Yes),
        1 => Just(Act::End),
    ]
}

proptest! {
    /// Whatever the user does and says, no event goes within three seconds of their own input,
    /// without an announcement or a yes that still counts, after the end, or for longer than the
    /// job said.
    #[test]
    fn no_event_goes_over_the_users_hands_or_without_their_leave(
        idle in 0_u64..10,
        estimate in 0_u64..40,
        acts in proptest::collection::vec((any_act(), 0_u64..4, any::<bool>()), 0..60),
    ) {
        let start = 100;
        let mut last_input = start - idle;
        let (mut lease, opening) =
            Lease::open(at(start), request(estimate), conditions(off_since(last_input))).unwrap();
        let mut is_told = matches!(opening, Opening::Announce(_));
        prop_assert_eq!(is_told, idle >= 5);
        let (mut has_leave, mut is_over) = (is_told, false);
        // When the first event of this stretch went, and how long earlier ones took.
        let (mut first, mut used) = (None, 0);
        let most = estimate.clamp(SHORTEST.as_secs(), LONGEST.as_secs());
        let mut now = start;
        for (act, seconds, is_polled) in acts {
            now += seconds;
            match act {
                Act::Nothing => {}
                Act::Touch => {
                    last_input = now;
                    has_leave &= !is_told && first.is_none();
                }
                Act::Yes => {
                    if lease.granted(at(now), off_since(last_input)) {
                        (has_leave, is_told, first) = (true, false, None);
                    }
                }
                Act::End => is_over |= lease.end(EndReason::Done),
            }
            if !is_polled {
                continue;
            }
            match lease.poll(at(now), off_since(last_input)) {
                Step::Go(until) => {
                    prop_assert!(has_leave && !is_over);
                    prop_assert!(now - last_input >= COUNTDOWN.as_secs());
                    let since = *first.get_or_insert(now);
                    prop_assert!(until > at(now) && until <= at(since + most - used));
                }
                Step::Wait(until) => prop_assert!(until > at(now) && !is_over),
                Step::Paused => {
                    used += first.map_or(0, |first: u64| last_input.saturating_sub(first));
                    first = None;
                }
                Step::Ended(_) => is_over = true,
            }
            if let Some(BusEvent::ForegroundLease { seconds_left, .. }) = lease.hud(at(now)) {
                prop_assert!(u64::from(seconds_left) <= most);
            }
        }
    }
}
