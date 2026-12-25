//! Which calls are taken up again.

use tokio::time::advance;

use super::*;
use crate::agents::{ENDED, NO_ROUTE};
use crate::node::BUSY;
use crate::tools::again::Unanswered;

const SECOND: Duration = Duration::from_secs(1);

type Calls = Unanswered<&'static str, u8>;

/// Makes the call `asked` once more, and settles it. Gives the request it takes up, if it does.
fn taken_up(calls: &Calls, asked: &'static str) -> Option<u8> {
    let open = calls.again(&asked)?;
    assert!(open.again);
    let request = open.request;
    open.answered(Ok(())).unwrap();
    Some(request)
}

#[tokio::test(start_paused = true)]
async fn a_call_is_kept_while_it_may_have_been_carried_out_unheard() {
    let refused = |code: &str| MeshError::Refused(Refusal::new(code, "no"));
    let away = MeshError::Away("it sleeps".to_owned());
    // Whether a first call is kept after each answer, and one that takes up another.
    for (answer, first, again) in [
        (Ok(()), false, false),
        (Err(MeshError::NoAnswer), true, true),
        (Err(MeshError::Unreadable), true, true),
        (Err(away), false, true),
        (Err(refused(BUSY)), false, true),
        (Err(refused(NO_ROUTE)), false, false),
        (Err(refused(ENDED)), false, false),
        (Err(MeshError::NoMachine), false, false),
        (Err(MeshError::Restarted), false, false),
    ] {
        let calls = Calls::default();
        assert_eq!(calls.open("a", 1).answered(answer.clone()), answer);
        assert_eq!(taken_up(&calls, "a"), first.then_some(1), "{answer:?}");
        drop(calls.open("a", 2));
        assert_eq!(calls.again(&"a").unwrap().answered(answer.clone()), answer);
        assert_eq!(taken_up(&calls, "a"), again.then_some(2), "{answer:?}");
        assert_eq!(taken_up(&calls, "a"), None, "one call takes it up");
    }
}

#[tokio::test(start_paused = true)]
async fn a_call_is_kept_for_five_minutes_from_when_it_was_last_lost() {
    let calls = Calls::default();
    let slow = calls.open("slow", 1);
    advance(100 * SECOND).await;
    drop(slow);
    drop(calls.open("old", 2));
    advance(299 * SECOND).await;
    drop(calls.again(&"slow"));
    advance(SECOND).await;
    assert_eq!(taken_up(&calls, "old"), None);
    advance(298 * SECOND).await;
    assert_eq!(taken_up(&calls, "slow"), Some(1), "it was lost once more");
}

#[tokio::test(start_paused = true)]
async fn a_call_is_not_kept_longer_because_this_computer_slept() {
    let calls = Calls::default();
    drop(calls.open("a", 1));
    // How long a sleep took is read from two clocks, one a moment after the other.
    calls.sleep(290 * SECOND);
    drop(calls.again(&"a").unwrap());
    advance(200 * SECOND).await;
    calls.sleep(110 * SECOND);
    assert_eq!(taken_up(&calls, "a"), None);
}

#[tokio::test(start_paused = true)]
async fn an_equal_call_is_the_same_one_while_the_first_still_waits() {
    let calls = Calls::default();
    let first = calls.open("a", 1);
    advance(400 * SECOND).await;
    let (again, meanwhile) = (calls.again(&"a").unwrap(), calls.open("a", 2));
    assert_eq!([first.again, again.again, meanwhile.again], [false, true, true]);
    assert_eq!([first.request, again.request, meanwhile.request], [1; 3]);
    assert!(calls.again(&"b").is_none());
}

#[tokio::test(start_paused = true)]
async fn the_last_of_equal_calls_says_what_came_of_them() {
    // Whoever made the second one hears no more of the first.
    for (first_ends_first, second_is_lost) in
        [(true, true), (true, false), (false, true), (false, false)]
    {
        let calls = Calls::default();
        let (first, second) = (calls.open("a", 1), calls.again(&"a").unwrap());
        let answer = |lost: bool| if lost { Err(MeshError::NoAnswer) } else { Ok(()) };
        let first = || drop(first.answered(answer(!second_is_lost)));
        let second = || drop(second.answered(answer(second_is_lost)));
        if first_ends_first {
            first();
            second();
        } else {
            second();
            first();
        }
        assert_eq!(taken_up(&calls, "a"), second_is_lost.then_some(1), "{first_ends_first}");
    }
}

#[tokio::test(start_paused = true)]
async fn of_more_lost_calls_than_are_kept_the_oldest_is_forgotten() {
    let calls: Unanswered<u8, u8> = Unanswered::default();
    let waits = calls.open(0, 0);
    for number in 1..66 {
        drop(calls.open(number, number));
    }
    let kept = [1, 2, 3, 65].map(|number| calls.again(&number).map(|open| open.request));
    assert_eq!(kept, [None, None, Some(3), Some(65)]);
    drop(waits);
    assert!(calls.again(&0).is_some(), "one that waits is not forgotten");
}
