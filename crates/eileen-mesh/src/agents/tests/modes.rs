//! For which agents the bypass mode is on, and which yes by it counts.

use eileen_contracts::mesh::{MAX_BYPASSES, PermitAnswer, Want, WantNeed};

use super::*;
use crate::mode::tests::{after, all, mode, one};
use crate::permit::tests::{permit, want};

const SECOND: Duration = Duration::from_secs(1);

/// Another computer that this one joined too.
fn other() -> MachineId {
    MachineId::parse("laptop").unwrap()
}

/// Agent 1 of [`home`], where something shows the mode.
fn shows() -> Agents {
    let mut agents = started();
    assert!(agents.modes.show());
    agents
}

/// `from` has these on. Gives what it is answered once whoever sits here can read all of it.
fn say(agents: &mut Agents, from: Option<&MachineId>, modes: &[Bypass]) -> Vec<Bypass> {
    says(agents, from, body(&ModeNow { bypass: modes.to_vec() }))
}

fn says(agents: &mut Agents, from: Option<&MachineId>, said: Body) -> Vec<Bypass> {
    let now = names(agents, from, said);
    for (_, on, _) in agents.shown() {
        agents.modes.stands(on.id);
    }
    from.map_or(now, |home| agents.modes.answer(home).unwrap())
}

/// Gives what is shown as `from` says this.
fn names(agents: &mut Agents, from: Option<&MachineId>, said: Body) -> Vec<Bypass> {
    let settled = agents.ask(from, name::MODE, said, &offers(), NOW).unwrap();
    assert_eq!((settled.order, settled.news), (None, Vec::new()), "that is nothing to do");
    serde_json::from_value::<ModeNow>(Value::Object(settled.answer)).unwrap().bypass
}

/// Agent `number` wants what only the mode allows. Gives a yes by it.
fn wants(agents: &mut Agents, number: u128) -> PermitAgent {
    let want: Want = want(&[WantNeed::Bypass]);
    let request = agents.record(id(number), AgentEvent::Wants(want.clone()), NOW)[0].seq;
    let yes = permit(&want, PermitAnswer::AllowOnce, PermitBy::Bypass);
    PermitAgent { agent: id(number), request, ..yes }
}

/// Whether agent 1 may do something by the mode now. If not, what it wants stays open.
fn is_let(agents: &mut Agents) -> bool {
    let yes = wants(agents, 1);
    let let_it = match ask(agents, name::PERMIT, &yes) {
        Ok(settled) => {
            assert_eq!(settled.order, Some(Order::Permit(yes.clone())));
            true
        }
        Err(refusal) => {
            assert_eq!(refusal.code, NO_MODE);
            assert_eq!(page(agents, 1, u64::MAX, 1).agent.wants, Some(yes.request));
            // Somebody can still say no, by the mode too.
            let no = PermitAgent { answer: PermitAnswer::Deny, ..yes };
            ask(agents, name::PERMIT, &no).unwrap();
            false
        }
    };
    assert_eq!(let_it, agents.covered(id(1)) != Covered::No);
    let_it
}

#[test]
fn a_home_says_what_is_on_and_the_newest_word_counts() {
    let mut agents = shows();
    assert!(!is_let(&mut agents), "it is off until it is on");
    let both = [all(1, 600), one(2, 1)];
    assert_eq!(say(&mut agents, Some(&home()), &both), both);
    let fixer = Some((id(1), Untrusted::new("fixer".to_owned())));
    assert_eq!(agents.shown(), [(home(), both[0], None), (home(), both[1], fixer)]);
    assert_eq!(agents.covered(id(1)), Covered::UntilOff, "the longest counts");
    assert_eq!(agents.covered(id(2)), Covered::No, "there is no such agent");
    assert!(is_let(&mut agents));

    assert_eq!(say(&mut agents, Some(&home()), &both[..1]), both[..1]);
    assert_eq!(agents.covered(id(1)), Covered::For(600 * SECOND));
    // Those that start later are among all of them.
    ask(&mut agents, name::START, &start(2)).unwrap();
    assert_eq!(agents.covered(id(2)), Covered::For(600 * SECOND));
    assert_eq!(say(&mut agents, Some(&home()), &[]), []);
    assert_eq!((agents.shown(), is_let(&mut agents)), (Vec::new(), false));
    assert_eq!(agents.modes.unheard(&home()), None, "home turned it off itself");
}

#[test]
fn nothing_counts_where_nothing_shows_it() {
    let mut agents = started();
    assert_eq!(say(&mut agents, Some(&home()), &[all(1, None)]), []);
    assert!(!is_let(&mut agents));
    assert!(agents.modes.show());
    assert_eq!(agents.shown(), [], "nothing was kept of it");
    assert_eq!(say(&mut agents, Some(&home()), &[all(2, None)]), [all(2, None)]);
    assert!(!agents.modes.show() && is_let(&mut agents), "one thing alone shows it");

    agents.modes.hide();
    assert_eq!((agents.shown(), is_let(&mut agents)), (Vec::new(), false));
    assert_eq!(agents.modes.unheard(&home()), Some(mode(2)));
    assert_eq!(say(&mut agents, Some(&home()), &[all(2, None), all(3, None)]), []);
    assert!(!agents.modes.show() && !is_let(&mut agents), "nor does anything after it");
}

/// A screen takes its time, and takes nothing while somebody marks text on it.
#[test]
fn nothing_counts_before_it_can_be_read_here() {
    let mut agents = shows();
    say(&mut agents, Some(&other()), &[all(4, None)]);
    let both = [all(1, None), all(2, 60)];
    let names_both = |agents: &mut Agents| {
        names(agents, Some(&home()), body(&ModeNow { bypass: both.to_vec() }))
    };
    assert_eq!(names_both(&mut agents), []);
    assert_eq!(agents.shown().len(), 3, "it is to be shown");
    assert_eq!((agents.modes.answer(&home()), is_let(&mut agents)), (None, false));
    assert_eq!(agents.modes.answer(&other()), Some(vec![all(4, None)]), "that one's can be read");

    agents.modes.stands(mode(2));
    assert_eq!(agents.covered(id(1)), Covered::For(60 * SECOND));
    assert_eq!(agents.modes.answer(&home()), None, "one of them cannot be read yet");
    assert_eq!(names_both(&mut agents), both[1..], "named again it is as far as it was");
    agents.modes.stands(mode(1));
    assert_eq!((agents.modes.answer(&home()), is_let(&mut agents)), (Some(both.to_vec()), true));
}

#[test]
fn one_that_is_over_before_it_can_be_read_never_counts() {
    for who in ["person", "time", "agent", "home"] {
        let mut agents = shows();
        let ending = Bypass { ends: after(600), ..one(1, 1) };
        let named = body(&ModeNow { bypass: vec![ending] });
        assert_eq!(names(&mut agents, Some(&home()), named.clone()), []);
        match who {
            "person" => assert!(agents.modes.end(|on| on.id == mode(1))),
            "time" => assert!(agents.modes.at(600 * SECOND)),
            "agent" => drop(agents.record(id(1), GONE, NOW)),
            _ => assert_eq!(say(&mut agents, Some(&home()), &[]), []),
        }
        // Its line comes to the screen after that.
        agents.modes.stands(mode(1));
        assert_eq!((agents.shown(), agents.covered(id(1))), (Vec::new(), Covered::No), "{who}");
        assert_eq!(agents.modes.answer(&home()), Some(Vec::new()), "{who}");
        let hears = (who != "home").then(|| mode(1));
        assert_eq!(agents.modes.unheard(&home()), hears, "{who}");
        assert_eq!(names(&mut agents, Some(&home()), named), [], "{who}");
        assert_eq!((agents.shown(), agents.modes.unheard(&home())), (Vec::new(), None), "{who}");
    }
}

#[test]
fn what_has_ended_here_stays_ended_for_as_long_as_its_home_names_it() {
    for who in ["person", "time", "agent"] {
        let mut agents = shows();
        let ending = Bypass { ends: after(600), ..one(1, 1) };
        assert_eq!(say(&mut agents, Some(&other()), &[all(4, 601)]), [all(4, 601)]);
        assert_eq!(say(&mut agents, Some(&home()), &[ending, all(2, None)]).len(), 2);
        match who {
            "person" => assert!(agents.modes.end(|on| on.id == mode(1))),
            "time" => assert!(agents.modes.at(600 * SECOND)),
            _ => drop(agents.record(id(1), GONE, NOW)),
        }
        assert_eq!(agents.shown().len(), 2, "{who}: nothing else ended");
        for named in [ending, one(1, 1), all(1, None)] {
            let shown = say(&mut agents, Some(&home()), &[named, all(3, None)]);
            assert_eq!(shown, [all(3, None)], "{who}");
            assert_eq!(agents.modes.unheard(&home()), None, "{who}: the answer said so");
        }
    }
}

/// Its home names it again by mistake, or since the two are paired anew. Or another one does, and
/// whoever shows them here would take the two for one.
#[test]
fn an_id_that_was_on_is_never_on_again() {
    for (ended, forgotten) in [(false, false), (true, false), (false, true), (true, true)] {
        let how = format!("ended here: {ended}, its home was forgotten: {forgotten}");
        let mut agents = shows();
        assert_eq!(say(&mut agents, Some(&home()), &[all(1, None)]), [all(1, None)]);
        if ended {
            assert!(agents.modes.end(|on| on.id == mode(1)));
        }
        if forgotten {
            agents.modes.keep(|_| false);
        } else {
            assert_eq!(say(&mut agents, Some(&home()), &[]), []);
        }
        assert_eq!((agents.shown(), agents.modes.unheard(&home())), (Vec::new(), None), "{how}");
        for fresh in [2, 3] {
            assert_eq!(say(&mut agents, Some(&home()), &[all(1, None)]), [], "{how}");
            assert_eq!((agents.shown(), is_let(&mut agents)), (Vec::new(), false), "{how}");
            let both = [all(1, None), all(fresh, None)];
            assert_eq!(say(&mut agents, Some(&home()), &both), both[1..], "{how}");
        }
        let both = [all(1, None), all(4, None)];
        assert_eq!(say(&mut agents, Some(&other()), &both), both[1..], "{how}");
        // Of two homes it is the first one's, and stays so.
        assert_eq!(say(&mut agents, Some(&home()), &both[1..]), [], "{how}");
        assert_eq!(agents.shown(), [(other(), both[1], None)], "{how}");
    }
}

/// Whoever sits here read what it was, and nobody would tell them that it is something else now.
#[test]
fn one_that_means_something_else_than_before_is_over() {
    let mut agents = shows();
    ask(&mut agents, name::START, &start(2)).unwrap();
    for (was, is) in [
        (one(1, 1), all(1, None)),
        (all(2, None), one(2, 1)),
        (one(3, 1), one(3, 2)),
        (all(4, 60), all(4, None)),
        (all(5, None), all(5, 60)),
    ] {
        assert_eq!(say(&mut agents, Some(&home()), &[was]), [was]);
        for named in [is, was, is] {
            assert_eq!(say(&mut agents, Some(&home()), &[named]), []);
            assert_eq!(agents.shown(), []);
        }
        assert_eq!(agents.modes.unheard(&home()), None, "each answer said so");
    }
}

#[test]
fn only_its_home_hears_that_one_has_ended_here_and_once() {
    let mut agents = shows();
    say(&mut agents, Some(&other()), &[all(3, None)]);
    say(&mut agents, Some(&home()), &[all(1, 60), all(2, None)]);
    assert!(!agents.modes.end(|on| on.id == mode(9)), "there is no such one");
    assert!(!agents.modes.at(59 * SECOND));
    assert!(agents.modes.end(|on| on.id == mode(2)));
    assert!(!agents.modes.end(|on| on.id == mode(2)), "it is over");
    assert!(agents.modes.at(60 * SECOND));
    assert_eq!(agents.modes.unheard(&other()), None);
    let heard = [(); 3].map(|()| agents.modes.unheard(&home()));
    assert_eq!(heard, [Some(mode(1)), Some(mode(2)), None]);
}

#[test]
fn a_mode_covers_the_agents_of_the_home_that_says_it() {
    let mut agents = shows();
    agents.ask(Some(&other()), name::START, body(&start(2)), &offers(), NOW).unwrap();
    // That computer names agent 1, all of its own, and one that nobody started.
    let named = [one(1, 1), all(2, None), one(3, 2), one(4, 9)];
    assert_eq!(say(&mut agents, Some(&other()), &named), [all(2, None), one(3, 2)]);
    assert!(!is_let(&mut agents));
    let yes = wants(&mut agents, 1);
    let refusal = agents.ask(Some(&other()), name::PERMIT, body(&yes), &offers(), NOW).unwrap_err();
    assert_eq!(refusal.code, NOT_YOURS);
    ask(&mut agents, name::PERMIT, &PermitAgent { answer: PermitAnswer::Deny, ..yes }).unwrap();
    // Nor does agent 1 of this home get what agent 2 has.
    assert_eq!(say(&mut agents, Some(&home()), &[one(1, 2)]), []);
    assert!(!is_let(&mut agents));
    assert_eq!(agents.covered(id(2)), Covered::UntilOff);

    // Each home says it for itself.
    assert_eq!(say(&mut agents, Some(&home()), &[one(6, 1)]), [one(6, 1)]);
    assert_eq!(say(&mut agents, Some(&other()), &[]), []);
    assert_eq!((agents.covered(id(2)), is_let(&mut agents)), (Covered::No, true));
    say(&mut agents, Some(&other()), &[all(7, None)]);
    agents.modes.keep(|homes| *homes != home());
    assert_eq!((agents.covered(id(2)), is_let(&mut agents)), (Covered::UntilOff, false));
    assert_eq!(agents.modes.unheard(&home()), None, "nothing is left of it");
    // Whoever is nobody's computer turns nothing on.
    assert_eq!(say(&mut agents, None, &[all(5, None)]), []);
}

#[test]
fn one_for_a_single_agent_covers_no_other_and_is_not_shown_once_that_one_has_ended() {
    let mut agents = shows();
    ask(&mut agents, name::START, &start(2)).unwrap();
    let both = [one(1, 1), one(2, 2)];
    assert_eq!(say(&mut agents, Some(&home()), &both[1..]), both[1..]);
    assert_eq!([1, 2].map(|number| agents.covered(id(number))), [Covered::No, Covered::UntilOff]);
    assert!(!is_let(&mut agents));
    agents.record(id(2), GONE, NOW);
    assert_eq!(say(&mut agents, Some(&home()), &both), both[..1]);
    // Nor is one that is new.
    assert_eq!(say(&mut agents, Some(&home()), &[one(3, 2)]), []);
}

/// A later release may narrow the mode in a way that this one could not keep to.
#[test]
fn one_that_says_something_unknown_is_not_shown() {
    let mut agents = shows();
    let (all_of_them, off) = (json!({"kind": "all"}), json!({"kind": "turned_off"}));
    let later = json!({"bypass": [
        {"id": mode(1), "covers": {"kind": "folder", "folder": "~/site"}, "ends": off},
        {"id": mode(2), "covers": all_of_them, "ends": {"kind": "calls", "count": 3}},
        {"id": mode(3), "covers": all_of_them, "ends": off},
    ]});
    let later = later.as_object().unwrap();
    // It stays so while that home names it.
    for _ in 0..2 {
        assert_eq!(says(&mut agents, Some(&home()), later.clone()), [all(3, None)]);
        assert_eq!(agents.shown(), [(home(), all(3, None), None)]);
        assert_eq!(agents.modes.unheard(&home()), None, "the answer said so");
    }
    let mut unknown = later.clone();
    unknown["bypass"].as_array_mut().unwrap().pop();
    assert_eq!(says(&mut agents, Some(&home()), unknown), []);
    assert!(!is_let(&mut agents));
    assert_eq!(say(&mut agents, Some(&home()), &[all(1, None), all(2, None)]), []);
}

#[test]
fn one_that_names_too_many_changes_nothing() {
    let mut agents = shows();
    say(&mut agents, Some(&home()), &[all(1, None)]);
    let many: Vec<_> = (0..=MAX_BYPASSES as u128).map(|number| all(number, None)).collect();
    for said in [many.clone(), vec![all(2, None), all(3, None), all(2, 5)]] {
        let said = ModeNow { bypass: said };
        assert_eq!(refused(&mut agents, name::MODE, &said), BAD_REQUEST);
        assert_eq!(agents.shown(), [(home(), all(1, None), None)]);
    }
    assert_eq!(say(&mut agents, Some(&home()), &many[1..]).len(), MAX_BYPASSES);
}

#[test]
fn the_time_runs_by_this_computers_count() {
    let mut agents = shows();
    agents.modes.at(100 * SECOND);
    // Its time was over when it came.
    assert_eq!(say(&mut agents, Some(&home()), &[all(1, 0), all(2, 60)]), [all(2, 60)]);
    assert!(!agents.modes.at(159 * SECOND) && is_let(&mut agents));
    assert_eq!(agents.shown(), [(home(), all(2, 1), None)]);
    assert!(agents.modes.at(160 * SECOND) && !is_let(&mut agents));
    // One that is named again has no more time by that, however long the word was on its way.
    say(&mut agents, Some(&home()), &[all(3, 60)]);
    agents.modes.at(170 * SECOND);
    for (says, left) in [(51, 50), (50, 50), (20, 20), (60, 20)] {
        assert_eq!(say(&mut agents, Some(&home()), &[all(3, says)]), [all(3, left)]);
        assert_eq!(agents.covered(id(1)), Covered::For(left * SECOND));
    }
    assert!(!agents.modes.at(189 * SECOND) && agents.modes.at(190 * SECOND));
}

#[test]
fn a_yes_that_was_taken_is_taken_again_after_the_mode() {
    let mut agents = shows();
    say(&mut agents, Some(&home()), &[all(1, None)]);
    let yes = wants(&mut agents, 1);
    let first = ask(&mut agents, name::PERMIT, &yes).unwrap();
    say(&mut agents, Some(&home()), &[]);
    let again = ask(&mut agents, name::PERMIT, &yes).unwrap();
    assert_eq!((again.order, again.answer), (None, first.answer), "its answer was lost");
    assert!(!is_let(&mut agents));
}

#[test]
fn a_yes_that_came_to_nothing_is_a_no_in_the_entries() {
    let mut agents = shows();
    say(&mut agents, Some(&home()), &[all(1, None)]);
    let yes = wants(&mut agents, 1);
    ask(&mut agents, name::PERMIT, &yes).unwrap();
    let says = |how| AgentEvent::Permitted { request: yes.request, how };
    let told = agents.take_back(id(1), yes.request, PermitEnd::Denied, NOW);
    let last = page(&mut agents, 1, yes.request, 9).entries;
    assert_eq!(last[1..], told, "its home reads what it was told");
    let last: Vec<_> = last.into_iter().map(|entry| entry.event).collect();
    assert_eq!(last, [says(PermitEnd::Allowed), says(PermitEnd::Denied)]);
    // Nothing comes after the last one of an agent.
    agents.record(id(1), GONE, NOW);
    assert_eq!(agents.take_back(id(1), yes.request, PermitEnd::Denied, NOW), []);
    assert_eq!(
        agents.take_back(id(2), yes.request, PermitEnd::Denied, NOW),
        [],
        "there is no such agent"
    );
}
