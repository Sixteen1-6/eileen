//! The mic button: in doubt, the mic is muted.

use eileen_contracts::hud::{Corner, HudInput, HudLayout, HudState};

use super::{
    UNMUTE, asking, at, click, draws, email, find, muted, muted_as, say, show, showing, state, up,
};
use crate::protocol::encode_state;
use crate::session::{Does, GONE};

#[test]
fn a_click_mutes_at_once_and_a_double_click_leaves_the_mic_muted() {
    let mut session = showing(&state());
    let mic = find(&session, &HudInput::Mute);
    assert_eq!(click(&mut session, mic, 10), Some(HudInput::Mute));
    assert_eq!(click(&mut session, mic, 100), Some(HudInput::Mute), "no answer yet");
    show(&mut session, &muted(), 120);
    assert_eq!(click(&mut session, mic, 200), Some(HudInput::Mute), "after it");
    let early = click(&mut session, mic, 1_110);
    assert_eq!(early, Some(HudInput::Mute), "the mute showed 990 ms ago");
    assert_eq!(click(&mut session, mic, 1_700), Some(UNMUTE));
}

#[test]
fn clicking_over_and_over_on_the_mic_ends_with_it_muted() {
    let mut session = showing(&muted());
    let mic = find(&session, &UNMUTE);
    assert_eq!(click(&mut session, mic, 1_000), Some(UNMUTE), "it listens");
    show(&mut session, &state(), 1_010);
    for ms in (1_200..6_000).step_by(200) {
        assert_eq!(click(&mut session, mic, ms), Some(HudInput::Mute), "at {ms} ms");
        show(&mut session, &muted_as(3), ms + 10);
    }
}

#[test]
fn a_mute_from_elsewhere_that_comes_with_the_answer_to_a_click_is_a_new_one() {
    let mut session = showing(&muted());
    let mic = find(&session, &UNMUTE);
    assert_eq!(click(&mut session, mic, 5_000), Some(UNMUTE));
    assert_eq!(click(&mut session, mic, 5_600), Some(UNMUTE), "no answer yet: still that mute");
    // The mic listened and was muted by voice between two states, so "Muted" never went away.
    for drawn in [false, true] {
        let mut session = session.clone();
        say(&mut session, &muted_as(3), 6_200);
        if drawn {
            draws(&mut session, 6_200);
        }
        let early = click(&mut session, mic, 6_300);
        assert_eq!(early, Some(HudInput::Mute), "the user may not know why");
        draws(&mut session, 6_300);
        assert_eq!(click(&mut session, mic, 7_000), Some(HudInput::Mute));
        let listen = HudInput::Unmute { epoch: 3 };
        assert_eq!(click(&mut session, mic, 7_500), Some(listen), "it names the new mute");
    }
}

#[test]
fn a_mute_the_display_could_not_show_is_new_when_it_shows_again() {
    // A core that starts again from an old snapshot can give a later mute the same number.
    for lost in [&b"{"[..], &encode_state(&state()).unwrap()] {
        for drawn in [false, true] {
            let mut session = showing(&muted());
            let mic = find(&session, &UNMUTE);
            let read = session.state_line(lost, up(5_000), at(5_000));
            assert_eq!(read.is_ok(), lost != b"{");
            if drawn {
                draws(&mut session, 5_000);
            }
            let safe = Some(HudInput::Mute);
            assert_eq!(click(&mut session, mic, 5_100), safe, "the safe reading");
            show(&mut session, &muted(), 6_000);
            assert_eq!(click(&mut session, mic, 6_900), safe);
            assert_eq!(click(&mut session, mic, 7_500), Some(UNMUTE));
        }
    }
}

/// The buttons of a question, which come and go with it, take none of their room.
#[test]
fn only_the_last_places_that_the_mic_has_left_are_kept() {
    let mut session = showing(&state());
    let layout = HudLayout { corner: Corner::TopLeft, ..state().layout };
    let there = HudState { layout, ..asking(&[email()]) };
    for ms in (0..100).step_by(2) {
        show(&mut session, &there, ms);
        show(&mut session, &state(), ms + 1);
    }
    assert_eq!(session.gone.len(), GONE);
    let mic = Does::Send(HudInput::Mute);
    assert!(session.gone.iter().all(|gone| gone.control.does == mic), "{:?}", session.gone);
}
