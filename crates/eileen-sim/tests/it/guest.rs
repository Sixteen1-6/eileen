//! Outside agents (section 6.17, acceptance 1): invariant 18 in every state that a few agents and
//! their user can reach, a scene at a time, with proof that the scenes get to all they are about.

use std::collections::BTreeSet;

use eileen_core::guest::{NotAsked, NotJoined, NotYet, Refusal, Reply, Told};
use eileen_sim::guest::{Fact, SCENES, Scene, explore, facts};

fn scene(name: &str) -> &'static Scene {
    SCENES.iter().find(|scene| scene.name == name).unwrap()
}

/// Goes through a scene. A change in the numbers is a change in what is checked, and is explained
/// in review.
fn covers(name: &str, states: usize, steps: u64, about: &[Fact]) {
    let explored = explore(scene(name)).unwrap_or_else(|found| panic!("{found}"));
    let missed: Vec<&Fact> = about.iter().filter(|fact| !explored.facts.contains(fact)).collect();
    assert!(missed.is_empty(), "it is about {missed:?}, and reaches only {:?}", explored.facts);
    assert_eq!((explored.states, explored.steps), (states, steps), "the states and steps");
}

/// One test per scene, and what each is about. Each is written as a function, so that a search for
/// its name finds it, and `cargo xtask pr-meta` does.
macro_rules! scenes {
    ($(
        #[test]
        fn $test:ident() = $name:literal, $states:literal states, $steps:literal steps, $about:expr;
    )*) => {
        $(
            #[test]
            fn $test() {
                covers($name, $states, $steps, &$about);
            }
        )*

        const ABOUT: &[(&str, &[Fact])] = &[$(($name, &$about)),*];
    };
}

scenes! {
    #[test]
    fn an_action_runs_only_after_a_yes_and_with_the_input_lock() =
        "an action that takes a yes and the input lock", 39_983 states, 661_577 steps, [
            Fact::AllowedBefore,
            Fact::Answered(Reply::NotYet(NotYet::Answer)),
            Fact::Answered(Reply::NotYet(NotYet::Input)),
            Fact::Answered(Reply::NotYet(NotYet::MadeAgain)),
            Fact::Answered(Reply::Refused(Refusal::NoAnswer)),
        ];
    #[test]
    fn an_app_takes_a_consent_or_a_yes_each_time() =
        "an app that takes a consent and the input lock", 28_800 states, 149_786 steps, [
            Fact::Answered(Reply::Refused(Refusal::Denied)),
        ];
    #[test]
    fn a_run_that_outlasts_its_call_is_picked_up_once() =
        "runs that outlast their calls", 8_759 states, 36_565 steps, [
            Fact::Result,
            Fact::Answered(Reply::StillRunning),
            Fact::PickedUp,
            Fact::Forgotten,
            Fact::Cancelled,
            Fact::Answered(Reply::Refused(Refusal::TookTooLong)),
            Fact::Answered(Reply::Refused(Refusal::Level)),
            Fact::Answered(Reply::Refused(Refusal::Never)),
            Fact::DoneAfterAll,
            Fact::JobEnded,
        ];
    #[test]
    fn a_call_is_held_from_its_arrival() =
        "calls that Eileen is still finding out about", 22_350 states, 227_182 steps, [
            Fact::NothingThere,
            Fact::Answered(Reply::NotYet(NotYet::Facts)),
            Fact::Answered(Reply::NotYet(NotYet::MadeAgain)),
            Fact::Answered(Reply::Refused(Refusal::Stopped)),
        ];
    #[test]
    fn the_last_of_several_same_calls_gets_what_is_kept_for_them() =
        "one call made again and again before Eileen has found out about it",
        59_599 states, 625_856 steps, [
            Fact::Answered(Reply::NotYet(NotYet::MadeAgain)),
            Fact::PickedUp,
            Fact::AllowedBefore,
            Fact::InTime,
        ];
    #[test]
    fn a_site_or_scheme_is_asked_about_until_three_noes() =
        "sites, schemes and noes", 53_213 states, 425_298 steps, [
            Fact::Answered(Reply::Refused(Refusal::Denied)),
            Fact::Answered(Reply::Refused(Refusal::Asking)),
            Fact::Answered(Reply::Refused(Refusal::AskedEnough)),
        ];
    #[test]
    fn only_the_user_connects_and_raises_an_agent() =
        "connecting and raising", 16_968 states, 289_391 steps, [
            Fact::NotAsked(NotAsked::OwnName),
            Fact::NotAsked(NotAsked::Barred),
            Fact::NotAsked(NotAsked::Open),
            Fact::NotAsked(NotAsked::NoAgent),
            Fact::NotAsked(NotAsked::Raised),
            Fact::Raised,
            Fact::NotJoined(NotJoined::Unknown),
            Fact::Closed,
            Fact::Answered(Reply::Refused(Refusal::Ended)),
        ];
    #[test]
    fn a_stop_ends_a_question_about_the_agent_itself() =
        "a stop while the user is asked about the agent itself", 8_418 states, 106_257 steps, [
            Fact::NotAsked(NotAsked::Barred),
            Fact::Raised,
            Fact::Answered(Reply::Refused(Refusal::Stopped)),
        ];
    #[test]
    fn a_key_lapses_when_nothing_is_heard_of_its_agent() =
        "keys that lapse", 8_068 states, 62_778 steps, [
            Fact::FirstCall,
            Fact::NotJoined(NotJoined::Ended),
        ];
    #[test]
    fn a_stop_closes_the_tools_and_tells_the_agent_once() =
        "stops", 10_447 states, 171_175 steps, [
            Fact::Answered(Reply::Refused(Refusal::Stopped)),
            Fact::CameOf(Told::Stopped),
            Fact::CameOf(Told::NotSeenToStop),
        ];
    #[test]
    fn a_stop_reaches_a_window_that_was_opened_since_the_last() =
        "a stop of an agent whose windows come and go", 43_126 states, 429_946 steps, [
            Fact::CameOf(Told::Stopped),
            Fact::CameOf(Told::NotReached),
        ];
    #[test]
    fn a_stop_reaches_the_agent_it_names_or_every_one() =
        "stops among two agents", 5_210 states, 94_444 steps, [
            Fact::CameOf(Told::NotReached),
        ];
    #[test]
    fn what_waits_ends_with_a_stop_and_with_a_new_key() =
        "a stop or a new key while something waits", 16_450 states, 138_234 steps, [
            Fact::Answered(Reply::Refused(Refusal::Stopped)),
            Fact::Answered(Reply::Refused(Refusal::CutOff)),
            Fact::Answered(Reply::Refused(Refusal::Ended)),
        ];
}

/// What takes more agents, connections or calls than a scene has. The machine's unit tests are
/// about it.
const MANY: [Fact; 3] = [
    Fact::NotAsked(NotAsked::Full),
    Fact::NotJoined(NotJoined::Full),
    Fact::Answered(Reply::Refused(Refusal::Full)),
];

#[test]
fn every_fact_is_the_business_of_a_scene_or_takes_many() {
    let names: Vec<&str> = SCENES.iter().map(|scene| scene.name).collect();
    assert_eq!(ABOUT.iter().map(|(name, _)| *name).collect::<Vec<_>>(), names, "a test each");
    let about = ABOUT.iter().flat_map(|(_, about)| about.iter().copied());
    assert_eq!(about.chain(MANY).collect::<BTreeSet<_>>(), facts(), "what a run can reach");
}
