//! Which calls are taken up again.

use tokio::time::advance;

use super::*;
use crate::tools::again::Unanswered;

#[tokio::test(start_paused = true)]
async fn only_a_call_without_an_answer_is_kept_and_for_five_minutes() {
    let calls: Unanswered<&str, u8> = Unanswered::default();
    let ends = |asked, request, answer: Result<(), MeshError>| {
        assert_eq!(calls.open(asked, request).answered(answer.clone()), answer);
    };
    ends("silent", 1, Err(MeshError::NoAnswer));
    ends("away", 2, Err(MeshError::Away(String::new())));
    ends("done", 3, Ok(()));
    drop(calls.open("given up", 4));
    let kept = ["silent", "away", "done", "given up"].map(|asked| calls.take(&asked));
    assert_eq!(kept, [Some(1), None, None, Some(4)]);
    assert_eq!(calls.take(&"silent"), None, "one call takes it up");

    drop(calls.open("old", 5));
    advance(Duration::from_secs(299)).await;
    drop(calls.open("new", 6));
    advance(Duration::from_secs(1)).await;
    assert_eq!((calls.take(&"old"), calls.take(&"new")), (None, Some(6)));
}

#[tokio::test(start_paused = true)]
async fn of_many_calls_without_an_answer_the_oldest_is_forgotten() {
    let calls: Unanswered<u8, u8> = Unanswered::default();
    for number in 0..17 {
        drop(calls.open(number, number));
    }
    assert_eq!((calls.take(&0), calls.take(&1), calls.take(&16)), (None, Some(1), Some(16)));
}
