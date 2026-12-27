//! Two computers that hold the same code, up to the key that each of them pins.

use tokio::time::sleep;

use super::*;

type Meets = Meeting<DuplexStream>;

/// Computers 1 and 2, which have met.
async fn met() -> (Meets, Meets) {
    let (near, far) = duplex(4096);
    let (one, two) = (roster(1), roster(2));
    let (near, far) = tokio::join!(
        dial_pairing(near, one.keys(), code(), None, fresh(3)),
        accept(far, &two, about(), offer, fresh(4)),
    );
    let (Ok(near), Ok(Accepted::Meeting(far))) = (near, far) else { panic!("they did not meet") };
    assert_eq!(near.comparison(), far.comparison(), "what their people compare");
    (near, *far)
}

#[tokio::test(start_paused = true)]
async fn a_yes_to_a_computer_that_has_left_or_said_no_counts_for_nothing() {
    // So often that chance alone never gets it right.
    for _ in 0..100 {
        let (near, far) = met().await;
        drop(near);
        assert_eq!(far.settle(ready(true)).await, Err(End::Cut));
        let (near, far) = met().await;
        near.refuse().await;
        assert_eq!(far.settle(ready(true)).await, Err(End::Refused));
    }
}

#[tokio::test(start_paused = true)]
async fn whoever_says_yes_last_pairs_only_if_the_other_computer_hears_it() {
    let (near, far) = met().await;
    // Its yes arrives. Then it sleeps: the connection is there, and nobody moves it.
    let mut near = std::pin::pin!(near.approve());
    assert!(timeout(SECOND, &mut near).await.is_err(), "nobody else has said yes");
    let last = far.approve().await.unwrap();
    let said = Instant::now();
    assert_eq!(last.key().await, Err(End::Silent));
    assert_eq!(said.elapsed(), HANDSHAKE_DEADLINE);
    assert!(matches!(near.await, Ok(Agreed { .. })), "it hears it when it wakes");
}

#[tokio::test]
async fn a_last_yes_that_a_reset_answers_was_not_heard() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (one, two) = (roster(1), roster(2));
    let dials = async {
        let stream = tcp(address).await?;
        // Dropping it resets the connection, as a computer does that knows it no more.
        stream.set_zero_linger().unwrap();
        dial_pairing(stream, one.keys(), code(), None, fresh(3)).await
    };
    let accepts = async {
        let (stream, _) = listener.accept().await.unwrap();
        accept(stream, &two, about(), offer, fresh(4)).await
    };
    let (Ok(mut near), Ok(Accepted::Meeting(far))) = tokio::join!(dials, accepts) else {
        panic!("they did not meet")
    };
    near.line.approve(near.pipe.out()).unwrap();
    near.pipe.flush().await.unwrap();
    let last = far.approve().await.unwrap();
    drop(near);
    assert_eq!(last.key().await, Err(End::Cut));
}

#[tokio::test(start_paused = true)]
async fn a_goodbye_after_a_sleep_does_not_say_that_the_last_yes_was_heard() {
    let key = roster(1).keys().public();
    for (slept, heard) in [(9 * SECOND, Ok(key)), (11 * SECOND, Err(End::Silent))] {
        let (mut near, far) = met().await;
        near.line.approve(near.pipe.out()).unwrap();
        near.pipe.flush().await.unwrap();
        let mut last = far.approve().await.unwrap();
        last.pipe.sleep(slept);
        // By then the other computer may have given up, and it hangs up in the same way.
        let (_, said) = tokio::join!(near.pipe.leave(), last.key());
        assert_eq!(said, heard, "{slept:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_person_who_does_not_approve_ends_the_pairing_at_both_ends() {
    for (here, there) in [(false, true), (true, false), (false, false)] {
        let (near, far) = met().await;
        // The other person takes a minute, which is longer than machines are given.
        let slowly = async {
            sleep(60 * SECOND).await;
            there
        };
        let ends = tokio::join!(near.settle(ready(here)), far.settle(slowly));
        assert_eq!(ends, (Err(End::Refused), Err(End::Refused)), "{here} and {there}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_yes_after_a_sleep_pairs_only_while_the_question_is_open() {
    for (slept, pairs) in [(60 * SECOND, true), (3600 * SECOND, false)] {
        let (mut near, far) = met().await;
        let sleeps = async {
            // The other person says yes meanwhile, so this yes is the last word.
            near.ask(sleep(SECOND)).await?;
            near.pipe.sleep(slept);
            near.approve().await?.key().await
        };
        let (near, far) = tokio::join!(sleeps, far.settle(ready(true)));
        if pairs {
            assert_eq!((near, far), (Ok(roster(2).keys().public()), Ok(roster(1).keys().public())));
        } else {
            assert_eq!((near, far), (Err(End::Link(LinkError::Late)), Err(End::Cut)));
        }
    }
}

#[tokio::test(start_paused = true)]
async fn only_a_computer_that_holds_the_code_uses_it_up() {
    let (one, two) = (roster(1), roster(2));
    let mut desk = Desk::default();
    desk.open(code(), None, Duration::ZERO);
    let accepts = |far| accept(far, &two, about(), || desk.offer(Duration::ZERO), fresh(4));
    let version = LinkError::NoCommonVersion;
    for (hello, end) in [([3, 1, 1, 1], End::Cut), ([3, 1, 1, 9], End::Link(version))] {
        let (mut stranger, far) = duplex(4096);
        stranger.write_all(&[MAGIC.as_slice(), &hello].concat()).await.unwrap();
        drop(stranger);
        assert_eq!(accepts(far).await.unwrap_err(), end, "it asks to pair and says no more");
    }
    let tries = async |typed| {
        let (near, far) = duplex(4096);
        let dials = dial_pairing(near, one.keys(), typed, None, fresh(3));
        let (dialled, accepted) = tokio::join!(dials, accepts(far));
        assert_eq!(dialled.is_ok(), accepted.is_ok(), "it finds the home where it got the code");
        accepted.err()
    };
    let wrong = tries(PairingCode::from_random([8; 20])).await;
    assert_eq!(wrong, Some(End::Link(LinkError::WrongCode)));
    // Two that hold it at the same moment, and one after them.
    let both = tokio::join!(tries(code()), tries(code()));
    assert!(matches!(both, (None, Some(End::NoOffer)) | (Some(End::NoOffer), None)), "{both:?}");
    assert_eq!(tries(code()).await, Some(End::NoOffer));
}
