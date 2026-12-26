//! What an entry holds of what an agent wants.

use eileen_contracts::mesh::{WantCovers, WantNeed, WantReason, WantText};

use super::*;

/// A want with so many bytes in each of its texts.
fn want(bytes: [usize; 7]) -> Want {
    let [tool, folder, what, part, rule, reason, about] =
        bytes.map(|bytes| Untrusted::new("x".repeat(bytes)));
    Want {
        tool,
        folder,
        shows: vec![WantText { what, text: part }],
        needs: vec![WantNeed::Yes],
        covers: WantCovers::ThisCall,
        why: vec![WantReason { rule, text: reason, about: Some(about) }],
        waits_s: 1_800,
    }
}

/// A want with so many items in each of its lists.
fn lists(shows: usize, needs: usize, why: usize) -> Want {
    let mut want = want([1; 7]);
    want.shows = vec![want.shows.remove(0); shows];
    want.needs = vec![WantNeed::Yes; needs];
    want.why = vec![want.why.remove(0); why];
    want
}

/// Whether an entry keeps `want`. What it does not keep whole, it does not keep at all.
fn is_kept(want: Want) -> bool {
    let event = AgentEvent::Wants(want);
    let kept = within(event.clone());
    assert!(kept == event || kept == AgentEvent::Other, "{kept:?}");
    kept == event
}

#[test]
fn what_an_agent_wants_is_kept_whole_or_not_at_all() {
    let mut most = [MAX_WANT_BYTES / 7; 7];
    most[0] += MAX_WANT_BYTES % 7;
    assert!(is_kept(want(most)));
    for text in 0..7 {
        let mut more = most;
        more[text] += 1;
        assert!(!is_kept(want(more)), "text {text}");
    }

    let (most, more) = (MAX_WANT_ITEMS, MAX_WANT_ITEMS + 1);
    assert!(is_kept(lists(most, most, most)));
    for many in [lists(more, 1, 1), lists(1, more, 1), lists(1, 1, more)] {
        assert!(!is_kept(many));
    }
}
