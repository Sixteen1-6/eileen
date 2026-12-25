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
async fn of_more_lost_calls_than_are_kept_the_oldest_is_forgotten() {
    let calls: Unanswered<u8, u8> = Unanswered::default();
    for number in 0..65 {
        drop(calls.open(number, number));
    }
    let kept = [0, 1, 64].map(|number| calls.again(&number).map(|open| open.request));
    assert_eq!(kept, [None, Some(1), Some(64)]);
}
