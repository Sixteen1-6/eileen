//! Which pages are read at once, and how much each asks for.

use super::*;

const SECOND: Duration = Duration::from_secs(1);

/// Somebody reads.
fn reads(state: &mut State, agent: u128, after: u64) -> Receiver<Answer> {
    let (asker, answer) = channel();
    let read = ReadAgent { agent: id(agent), after, limit: 100 };
    state.ask(name::READ, body(&read), asker, Duration::ZERO).unwrap();
    answer
}

/// What is read from now on, and by which requests.
fn made(wire: &mut Wire, state: &mut State) -> Vec<(u64, ReadAgent)> {
    let made = wire.made(state).into_iter();
    made.map(|(asked, _, with)| (asked, read(with).unwrap())).collect()
}

/// The page that `asked` for comes with all that it wants of nine entries.
fn comes(state: &mut State, (asked, read): (u64, ReadAgent)) {
    let page = runs(9).page(read.agent, read.after, read.limit.into());
    state.heard(Heard::Answer { id: asked, answer: Ok(page) });
}

#[test]
fn people_read_a_few_pages_at_a_time_and_orders_go_ahead_of_the_rest() {
    let (mut state, mut wire) = (State::default(), Wire::default());
    wire.link(&mut state, Ok(listed([])));
    let mut pages: Vec<_> = (1..=5).map(|agent| reads(&mut state, agent, 0)).collect();
    let _order = order(&mut state, ORDER);
    // An agent alone is no page.
    let _alone = reads(&mut state, 6, u64::MAX);
    let first = wire.made(&mut state);
    let names: Vec<_> = first.iter().map(|(_, name, _)| name.as_str()).collect();
    assert_eq!(names, [name::READ, name::READ, ORDER, name::READ]);
    assert_eq!(first[3].2["agent"], json!(id(6)));

    let mut on_way: VecDeque<_> = first
        .into_iter()
        .take(MAX_READS)
        .map(|(asked, _, with)| (asked, read::<ReadAgent>(with).unwrap()))
        .collect();
    let mut turns = Vec::new();
    while let Some(page) = on_way.pop_front() {
        turns.push(page.1.agent);
        comes(&mut state, page);
        on_way.extend(made(&mut wire, &mut state));
        assert!(on_way.len() <= MAX_READS);
    }
    assert_eq!(turns, (1..=5).map(id).collect::<Vec<_>>());
    for page in &mut pages {
        assert_eq!(page.try_recv().unwrap().unwrap()["entries"].as_array().unwrap().len(), 9);
    }
}

#[test]
fn people_and_what_is_missing_here_each_have_a_place() {
    let (mut state, mut wire) = (State::default(), Wire::default());
    wire.link(&mut state, Ok(listed([])));
    for agent in 1..=4 {
        state.heard(runs(9).news(id(agent)));
    }
    let mut on_way = made(&mut wire, &mut state);
    let _pages = [11, 12, 13].map(|agent| reads(&mut state, agent, 0));
    assert!(wire.made(&mut state).is_empty(), "both places are taken");
    let mut turns = Vec::new();
    // The older one comes first each time.
    while !on_way.is_empty() {
        let page = on_way.remove(0);
        turns.push(page.1.agent);
        comes(&mut state, page);
        on_way.extend(made(&mut wire, &mut state));
        assert!(on_way.len() <= MAX_READS);
    }
    assert_eq!(turns, [1, 2, 11, 3, 12, 4, 13].map(id));
}

#[test]
fn a_page_that_nobody_waits_for_any_more_takes_its_place_until_it_comes() {
    let (mut state, mut wire) = (State::default(), Wire::default());
    wire.link(&mut state, Ok(listed([])));
    let gone = [1, 2].map(|agent| reads(&mut state, agent, 0));
    let _page = reads(&mut state, 3, 0);
    let on_way = made(&mut wire, &mut state);
    drop(gone);
    assert!(wire.made(&mut state).is_empty(), "their computer sends both all the same");
    comes(&mut state, on_way[0]);
    assert_eq!(made(&mut wire, &mut state)[0].1.agent, id(3));
    state.heard(Heard::Expired(on_way[1].0));
    assert!(wire.made(&mut state).is_empty(), "nobody wants that one again");
}

#[test]
fn whoever_left_keeps_no_place_for_a_page_that_was_not_asked_for_yet() {
    let (mut state, mut wire) = (State::default(), Wire::default());
    wire.link(&mut state, Ok(listed([])));
    for agent in 1..=3 {
        state.heard(runs(9).news(id(agent)));
    }
    let on_way = made(&mut wire, &mut state);
    drop(reads(&mut state, 11, 0));
    comes(&mut state, on_way[0]);
    let next: Vec<_> = made(&mut wire, &mut state).iter().map(|(_, read)| read.agent).collect();
    assert_eq!(next, [id(3)]);
}

#[test]
fn a_page_that_waited_for_its_place_does_not_count_as_slow() {
    let (mut state, mut wire) = (State::default(), Wire::default());
    wire.link(&mut state, Ok(listed([])));
    let _pages: Vec<_> = (1..=6).map(|agent| reads(&mut state, agent, 0)).collect();
    // Two at a time, and none takes longer on its way than pages may.
    for seconds in [4, 8, 12] {
        let on_way = made(&mut wire, &mut state);
        let limits: Vec<_> = on_way.iter().map(|(_, read)| read.limit).collect();
        assert_eq!(limits, [100; MAX_READS], "those that come after {seconds} s");
        state.at(seconds * SECOND);
        for page in on_way {
            comes(&mut state, page);
        }
    }
}

#[test]
fn what_a_slow_connection_brings_in_time_is_known_on_the_next() {
    let mut wire = Wire::default();
    let (mut state, missing) = behind(&mut wire);
    state.at(20 * SECOND);
    state.heard(Heard::Expired(missing));
    state.up(&run(1), Duration::ZERO);
    let made = wire.made(&mut state);
    assert_eq!((made[0].1.as_str(), &made[1].2["limit"]), (name::LIST, &json!(1)));
}

#[test]
fn a_page_that_is_late_is_asked_for_again_with_less() {
    let mut wire = Wire::default();
    let (mut state, missing) = behind(&mut wire);
    let _page = reads(&mut state, 2, 0);
    let theirs = made(&mut wire, &mut state)[0].0;
    state.at(20 * SECOND);
    state.heard(Heard::Expired(missing));
    state.heard(Heard::Expired(theirs));
    let limits = |pages: &[(u64, ReadAgent)]| -> Vec<_> {
        pages.iter().map(|(_, read)| (read.agent, read.after, read.limit)).collect()
    };
    let again = made(&mut wire, &mut state);
    assert_eq!(limits(&again), [(id(1), 0, 1), (id(2), 0, 1)]);
    // Two entries would have come in five seconds.
    state.at(22 * SECOND);
    comes(&mut state, again[0]);
    let next = made(&mut wire, &mut state);
    assert_eq!(limits(&next), [(id(1), 1, 2)]);

    // Over a quick connection somebody gets as much as they want, also when it was less before.
    comes(&mut state, next[0]);
    state.up(&run(1), Duration::ZERO);
    let theirs = wire.made(&mut state).pop().unwrap();
    let wanted = ReadAgent { agent: id(2), after: 0, limit: 100 };
    assert_eq!(theirs.2, body(&wanted));
}
