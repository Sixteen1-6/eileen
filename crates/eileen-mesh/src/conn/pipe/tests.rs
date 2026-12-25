use tokio::io::duplex;

use super::*;

#[test]
fn what_waits_is_counted_without_what_is_left_of_the_answers() {
    let mut pipe = Pipe::new(duplex(1).0);
    let counts = |pipe: &Pipe<_>| (pipe.unsent(), pipe.unasked(), pipe.owed());
    pipe.queue(&[0; 10]);
    let from = pipe.end();
    pipe.queue(&[0; 100]);
    pipe.answers(from);
    pipe.queue(&[0; 5]);
    assert_eq!(counts(&pipe), (115, 15, 1));
    // The first ten, and forty of the answer.
    pipe.wrote(Ok(50));
    assert_eq!(counts(&pipe), (65, 5, 1));
    let from = pipe.end();
    pipe.queue(&[0; 1000]);
    pipe.answers(from);
    pipe.queue(&[0; 7]);
    assert_eq!(counts(&pipe), (1072, 12, 2));
    // The rest of that answer, and three of the five after it.
    pipe.wrote(Ok(63));
    assert_eq!(counts(&pipe), (1009, 9, 1));
    pipe.wrote(Ok(1009));
    assert_eq!(counts(&pipe), (0, 0, 0));
}
