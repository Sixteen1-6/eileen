//! How loud the computer is, and who may change that.

use super::leave::{callers, company};
use super::*;

impl Desktop {
    async fn volume(&self, caller: CallOrigin, action: Value) -> Answer {
        self.call_as(caller, "desktop_volume", json!({ "action": action })).await
    }

    /// Changes the volume because the user has just asked for it, and says how loud it is in the
    /// end.
    async fn sound(&self, action: Value) -> (String, (u8, bool)) {
        let answer = self.volume(CallOrigin::Core, action).await;
        (text(&answer), *lock(&self.screen.sound))
    }
}

fn set(pct: u8) -> Value {
    json!({ "set": { "pct": pct } })
}

fn step(delta_pct: i8) -> Value {
    json!({ "step": { "delta_pct": delta_pct } })
}

fn mute(is_muted: bool) -> Value {
    json!({ "mute": is_muted })
}

#[tokio::test(start_paused = true)]
async fn the_volume_goes_where_it_is_asked_to_and_the_answer_says_where_it_is() {
    let desktop = at_work();
    *lock(&desktop.screen.sound) = (40, false);
    for (action, told, sound) in [
        ("get".into(), "at 40 percent", (40, false)),
        (set(40), "at 40 percent already", (40, false)),
        (set(65), "at 65 percent", (65, false)),
        (step(10), "at 75 percent", (75, false)),
        (step(90), "at 100 percent", (100, false)),
        (step(5), "at 100 percent already", (100, false)),
        (set(100), "at 100 percent already", (100, false)),
        (mute(true), "at 100 percent, and it is muted", (100, true)),
        (mute(true), "at 100 percent already, and it is muted", (100, true)),
        ("get".into(), "at 100 percent, and it is muted", (100, true)),
        // It sounds again only once that is asked for.
        (step(-30), "at 70 percent, and it is muted", (70, true)),
        (step(0), "at 70 percent already, and it is muted", (70, true)),
        (set(70), "at 70 percent already, and it is muted", (70, true)),
        (set(60), "at 60 percent, and it is muted", (60, true)),
        (set(80), "at 80 percent, and it is muted", (80, true)),
        (step(-128), "at 0 percent, and it is muted", (0, true)),
        (step(1), "at 1 percent", (1, false)),
        (step(-128), "at 0 percent", (0, false)),
        (set(100), "at 100 percent", (100, false)),
        (mute(true), "at 100 percent, and it is muted", (100, true)),
        // The key for it does so too, though there is nothing louder.
        (step(1), "at 100 percent", (100, false)),
        (mute(true), "at 100 percent, and it is muted", (100, true)),
        (mute(false), "at 100 percent", (100, false)),
    ] {
        let said = desktop.sound(action.clone()).await;
        assert_eq!(said, (format!("The volume is {told}.\n"), sound), "{action}");
    }
    let (why, _) = desktop.sound(set(101)).await;
    assert_eq!(why, "the volume goes from 0 to 100, not to 101");
    desktop.screen.is_fixed.store(true, Ordering::SeqCst);
    let stayed = "the sound output stayed as it was: it may have a fixed level, or move only in \
                  larger steps";
    for action in [set(50), step(-1), mute(true)] {
        assert_eq!(desktop.sound(action).await.0, stayed);
    }
}

#[tokio::test(start_paused = true)]
async fn the_answer_about_the_volume_holds_what_takes_it_back() {
    let desktop = at_work();
    *lock(&desktop.screen.sound) = (40, true);
    let level = |percent, muted| json!({ "percent": percent, "muted": muted });
    for (action, previous, current) in [
        (step(10), level(40, true), level(50, false)),
        (mute(true), level(50, false), level(50, true)),
        (set(60), level(50, true), level(60, true)),
        (set(60), level(60, true), level(60, true)),
    ] {
        let answer = desktop.volume(CallOrigin::Core, action.clone()).await;
        assert_eq!((answer.result.rung, &answer.says), (Some(Rung::AppApi), &None));
        assert_eq!(checked(&answer), Some(("volume_read_back", &current)), "{action}");
        let expected = json!({ "previous": previous, "current": current });
        assert_eq!(output::<Value>(answer), expected, "{action}");
    }
    let answer = desktop.volume(CallOrigin::Core, "get".into()).await;
    assert_eq!(checked(&answer), None, "nothing was changed");
    assert_eq!(output::<Value>(answer), level(60, true));
}

/// Loud and muted, and turned down. Were it to sound while that is taken back, it would be loud.
#[tokio::test(start_paused = true)]
async fn what_was_muted_all_along_stays_silent_while_it_is_taken_back() {
    let desktop = at_work();
    *lock(&desktop.screen.sound) = (80, true);
    let answer = desktop.volume(CallOrigin::Session, step(-50)).await;
    let previous = output::<Value>(answer)["previous"].clone();
    desktop.screen.always(|screen, _| assert!(lock(&screen.sound).1, "it sounds"));
    let level = u8::try_from(previous["percent"].as_u64().unwrap()).unwrap();
    for action in [mute(previous["muted"].as_bool().unwrap()), set(level)] {
        desktop.sound(action).await;
    }
    assert_eq!(*lock(&desktop.screen.sound), (80, true));
}

/// The user, and whoever is in a call with them, listen by it.
#[tokio::test(start_paused = true)]
async fn nobody_but_the_user_changes_the_volume_in_a_call_or_a_presentation() {
    for (caller, is_the_user) in callers() {
        for (case, why, happens) in company() {
            // Whether they are at the keyboard makes no difference to what they hear.
            let why = why.filter(|_| !is_the_user && case != "idle");
            for action in [set(80), step(-10), mute(true), set(40)] {
                let desktop = at_work();
                *lock(&desktop.screen.sound) = (40, false);
                happens(&desktop.screen);
                let answer = desktop.volume(caller.clone(), action.clone()).await;
                let case = format!("{case}: {caller:?} {action}, {}", text(&answer));
                assert_eq!(answer.result.is_error, why.is_some(), "{case}");
                assert!(why.is_none_or(|why| text(&answer).starts_with(why)), "{case}");
                let is_changed = why.is_none() && action != set(40);
                assert_eq!(desktop.screen.changes().len(), usize::from(is_changed), "{case}");
            }
            let desktop = at_work();
            happens(&desktop.screen);
            let answer = desktop.volume(caller.clone(), "get".into()).await;
            assert_eq!(text(&answer), "The volume is at 0 percent.\n", "{case}: anybody may ask");
            assert_eq!(desktop.screen.asked(), ["volume"], "{case}");
        }
    }
    // Without the windows nobody knows whether an app records the screen.
    let desktop = at_work();
    desktop.screen.fail("windows", PlatformError::Unavailable { what: "the windows" });
    assert!(desktop.volume(CallOrigin::Session, set(80)).await.result.is_error);
    assert_eq!(desktop.sound(set(80)).await.1, (80, false));
}

/// The user has muted a laptop in a meeting, where no call and no presentation says so.
#[tokio::test(start_paused = true)]
async fn a_muted_computer_sounds_again_only_when_the_user_has_asked_for_it() {
    let why = "the computer is muted, and only the user has it sound again: ask them";
    for (caller, is_the_user) in callers() {
        // The user has agreed to each step of a recipe.
        let may = is_the_user || matches!(caller, CallOrigin::Replay { .. });
        for (action, sound) in [
            (mute(false), (30, !may)),
            (step(10), (40, !may)),
            (step(-10), (20, true)),
            (set(80), (80, true)),
        ] {
            let desktop = at_work();
            *lock(&desktop.screen.sound) = (30, true);
            let answer = desktop.volume(caller.clone(), action.clone()).await;
            let case = format!("{caller:?} {action}: {}", text(&answer));
            assert_eq!(*lock(&desktop.screen.sound), sound, "{case}");
            let is_refused = action == mute(false) && !may;
            assert_eq!(text(&answer) == why, is_refused, "{case}");
            assert_eq!(answer.result.is_error, is_refused, "{case}");
        }
        let desktop = at_work();
        let answer = desktop.volume(caller, mute(false)).await;
        assert_eq!(text(&answer), "The volume is at 0 percent already.\n", "it is not muted");
    }
}

/// The user turns it down themselves while the system is still asked whether they are in a call.
#[tokio::test(start_paused = true)]
async fn a_step_starts_from_where_the_volume_is_by_then() {
    let desktop = at_work();
    *lock(&desktop.screen.sound) = (40, false);
    desktop.screen.always(|screen, _| {
        if lock(&screen.asked).last() == Some(&"presentation") {
            *lock(&screen.sound) = (20, false);
        }
    });
    let answer = desktop.volume(CallOrigin::Session, step(5)).await;
    assert_eq!(text(&answer), "The volume is at 25 percent.\n");
}

#[tokio::test(start_paused = true)]
async fn a_change_of_the_volume_that_may_have_come_is_told_so() {
    let late = || PlatformError::DeadlineExceeded { call: "the output" };
    let refused = || PlatformError::Refused { what: "the output", reason: "it has no volume" };
    let failed = || PlatformError::Os { call: "SetMute", code: 5 };
    let look = "so nobody knows what came of the change: look before you retry";
    let os_error = format!("SetMute failed with OS error 5, {look}");
    let too_late = format!("no answer came in time, {look}");
    for (question, error, why) in [
        ("volume", failed(), "SetMute failed with OS error 5"),
        ("volume", refused(), "the output was refused: it has no volume"),
        ("set volume", failed(), &os_error),
        ("set volume", late(), &too_late),
        ("set volume", refused(), "the output was refused: it has no volume"),
    ] {
        let desktop = at_work();
        desktop.screen.fail(question, error);
        assert_eq!(desktop.sound(step(5)).await.0, why, "{question}");
    }
    // It can be set, and then nobody says how loud it is.
    for error in [failed(), refused()] {
        let desktop = at_work();
        let why = format!("{error}, {look}");
        desktop.screen.always(move |screen, _| {
            if lock(&screen.asked).last() == Some(&"set volume") {
                screen.fail("volume", error.clone());
            }
        });
        assert_eq!(desktop.sound(step(5)).await, (why, (5, false)));
    }
}

/// Two steps that both began at the same level would make one.
#[tokio::test(start_paused = true)]
async fn changes_of_the_volume_come_one_after_the_other() {
    let desktop = at_work();
    desktop.screen.always(|_, _| (0..100).for_each(|_| std::thread::yield_now()));
    let up = || desktop.volume(CallOrigin::Session, step(7));
    let _said = tokio::join!(up(), up(), up(), up(), up(), up(), up(), up());
    assert_eq!(*lock(&desktop.screen.sound), (56, false));
}

impl Desktop {
    /// Lets a session's step hang after so many questions, and ends that once `then` is over.
    async fn hung<T>(&self, questions: usize, then: impl AsyncFnOnce() -> T) -> (Answer, T) {
        let (gate, (hangs, has_hung)) = (Arc::new(Barrier::new(2)), oneshot::channel());
        let held = Arc::clone(&gate);
        self.screen.asked();
        self.screen.after(questions, move |_| {
            hangs.send(()).unwrap();
            held.wait();
        });
        let meanwhile = async {
            has_hung.await.unwrap();
            let given = then().await;
            tokio::time::advance(LONGEST).await;
            given
        };
        let (answer, given) = tokio::join!(self.volume(CallOrigin::Session, step(5)), meanwhile);
        gate.wait();
        while Arc::strong_count(&self.server.0) > 1 {
            std::thread::yield_now();
        }
        (answer, given)
    }
}

const SLOW: &str = "the desktop took too long to answer: try again";

/// What the system says of a call or of the windows has nothing to do with the sound.
#[tokio::test(start_paused = true)]
async fn the_user_can_mute_while_somebody_elses_change_hangs() {
    let desktop = at_work();
    desktop.volume(CallOrigin::Session, step(5)).await;
    let usual = desktop.screen.asked();
    let before_the_sound = usual.iter().position(|asked| *asked == "volume").unwrap();
    assert_eq!(before_the_sound, 3, "{usual:?}");
    for at in 1..=before_the_sound {
        let desktop = at_work();
        let (hung, (told, _)) = desktop.hung(at, async || desktop.sound(mute(true)).await).await;
        assert_eq!(told, "The volume is at 0 percent, and it is muted.\n");
        assert_eq!(text(&hung), SLOW);
        assert_eq!(*lock(&desktop.screen.sound), (0, true), "the other one came too late");
    }
}

/// No change begins once nobody waits for it, and the next caller does not wait as long.
#[tokio::test(start_paused = true)]
async fn a_sound_system_that_hangs_keeps_nobody_waiting() {
    let unsure = "no answer came in time, so nobody knows what came of the change: look before \
                  you retry";
    for (at, first, sound) in [(4, SLOW, 0), (5, unsure, 5)] {
        let desktop = at_work();
        let next = async || {
            desktop.screen.asked();
            let time = async {
                // The clock stands still until all is asked that comes before its turn.
                while lock(&desktop.screen.asked).last() != Some(&"windows") {
                    tokio::task::yield_now().await;
                }
                loop {
                    (0..1_000).for_each(|_| std::thread::yield_now());
                    tokio::time::advance(Duration::from_millis(10)).await;
                }
            };
            tokio::select! {
                next = desktop.volume(CallOrigin::Session, step(5)) => next,
                () = time => unreachable!(),
            }
        };
        let (hung, next) = desktop.hung(at, next).await;
        assert_eq!((text(&hung).as_str(), text(&next).as_str()), (first, SLOW));
        assert!(next.result.duration_ms < 3_000, "{} ms", next.result.duration_ms);
        assert_eq!(*lock(&desktop.screen.sound), (sound, false));
        assert_eq!(desktop.sound(step(5)).await.1, (sound + 5, false), "the next has its turn");
    }
}
