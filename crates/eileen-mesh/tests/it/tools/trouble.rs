//! What the tools do about computers and agents that fail them.

use std::collections::BTreeSet;
use std::slice::from_ref;

use super::*;

/// Lets the second computer say that it has an agent of the first.
pub(super) async fn claim(world: &World, agent: &Value) {
    let agent: AgentId = serde_json::from_value(agent.clone()).unwrap();
    let (route, laptop) = (Route::CLAUDE, MachineId::from_random([1; 16]));
    let [label, folder, task] = ["claimed", "", "two"].map(str::to_owned);
    let claims = StartAgent { agent, route, label, folder, model: None, task };
    Carried(world.net.clone()).start(&laptop, claims).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn an_agent_is_found_on_the_computer_that_has_it() {
    let world = World::new(&["Desk", "Laptop", "Mac"]);
    let agent = world.start("Laptop", "one").await;
    // Another Eileen, which started nothing.
    let after = world.another();
    let tell = async |text: &str| {
        let asked = Instant::now();
        let told = after.call("mesh_tell", json!({"agent": agent, "text": text})).await.unwrap();
        assert_eq!(told["machine"], "Laptop");
        asked.elapsed()
    };
    after.net.set(0, Way::Silent);
    let takes = tell("two").await;
    assert_eq!(takes, SECOND * 10, "one that keeps silent does not take all the time");
    assert_eq!(tell("three").await, SECOND * 10, "it may have the agent too, so it is asked again");
    after.net.set(0, Way::There);
    tell("four").await;
    after.net.set(0, Way::Silent);
    assert_eq!(tell("five").await, Duration::ZERO, "it is known now where the agent is");

    let lost = after.call("mesh_stop", json!({"agent": nobody()})).await.unwrap_err();
    // The list shows a silent one as up, so to wait until it is up would be no advice.
    let next = "It may be on one that could not: \"Desk\". mesh_list shows why. Call again when it \
                can be asked.";
    assert!(lost.ends_with(next), "{lost}");
    after.net.set(0, Way::There);
    let lost = after.call("mesh_stop", json!({"agent": nobody()})).await.unwrap_err();
    assert!(lost.starts_with("No computer has the agent") && !lost.contains("Desk"), "{lost}");
}

#[tokio::test(start_paused = true)]
async fn a_computer_cannot_pass_off_an_agent_of_another_ones_as_its_own() {
    let world = World::new(&["Desk", "Laptop"]);
    let agent = world.start("Desk", "one").await;
    claim(&world, &agent).await;
    let tell = json!({"agent": agent, "text": "more"});
    let told = world.call("mesh_tell", tell.clone()).await.unwrap();
    assert_eq!((&told["machine"], &told["name"]), (&json!("Desk"), &json!("player")));
    // Another Eileen has only their word for it.
    let after = world.another();
    let two = after.call("mesh_tell", tell).await.unwrap_err();
    assert!(two.starts_with("Two computers say that they have the agent"), "{two}");
    let two = after.call("mesh_wait", json!({"agents": [agent]})).await.unwrap_err();
    assert!(two.starts_with("Two computers say that they have the agent"), "{two}");
}

#[tokio::test(start_paused = true)]
async fn what_another_call_found_meanwhile_counts_for_a_look_that_found_nothing() {
    let world = World::new(&["Desk", "Laptop"]);
    let agent = world.start("Desk", "one").await;
    let after = world.another();
    let tell = |text: &str| after.call("mesh_tell", json!({"agent": agent, "text": text}));
    // Desk answers the first look. The second begins before that one is over, and gets no answer.
    after.net.set(0, Way::Late(2));
    let second = async {
        sleep(SECOND).await;
        after.net.set(0, Way::Silent);
        let there = async {
            sleep(SECOND / 2).await;
            after.net.set(0, Way::There);
        };
        tokio::join!(tell("three"), there).0
    };
    let (first, second) = tokio::join!(tell("two"), second);
    assert_eq!([first, second].map(|told| told.unwrap()["machine"].clone()), ["Desk", "Desk"]);
}

#[tokio::test(start_paused = true)]
async fn of_two_calls_that_look_for_an_agent_at_once_both_ask_one_computer() {
    let world = World::new(&["Desk", "Laptop"]);
    let agent = world.start("Desk", "one").await;
    let after = world.another();
    let tell = |text: &str| after.call("mesh_tell", json!({"agent": agent, "text": text}));
    // The first look sees it on Desk alone. The second begins before that one is over, ends after
    // it, and sees the agent on Laptop alone.
    after.net.set(0, Way::Late(2));
    let second = async {
        sleep(SECOND).await;
        claim(&after, &agent).await;
        after.net.set(0, Way::Restarted);
        after.net.set(1, Way::Late(2));
        let there = async {
            sleep(SECOND / 2).await;
            after.net.set(0, Way::There);
            after.net.set(1, Way::There);
        };
        tokio::join!(tell("three"), there).0
    };
    let (first, second) = tokio::join!(tell("two"), second);
    for told in [first, second] {
        assert_eq!(told.unwrap()["machine"], "Desk");
    }
    assert_eq!(after.net.asked(1, name::TELL).len(), 0);
}

#[tokio::test(start_paused = true)]
async fn an_agent_of_a_forgotten_computer_is_lost() {
    let world = World::new(&["Desk", "Laptop"]);
    let agent = world.start("Desk", "work").await;
    world.net.set(0, Way::Forgotten);
    let (waited, took) = world.wait(&[&agent], 45).await;
    assert_eq!((took, ids(&waited, "lost")), (Duration::ZERO, vec![agent.clone()]));
    let tell = json!({"agent": agent, "text": "a"});
    let words = world.call("mesh_tell", tell.clone()).await.unwrap_err();
    assert!(words.contains("is not paired with this computer any more"), "{words}");
    // Another Eileen has not even heard of it.
    let after = world.another();
    let words = after.call("mesh_tell", tell).await.unwrap_err();
    assert!(words.starts_with("No computer has the agent"), "{words}");
    let (waited, took) = after.wait(&[&agent], 45).await;
    assert_eq!((took, ids(&waited, "lost")), (Duration::ZERO, vec![agent]));
}

#[tokio::test(start_paused = true)]
async fn an_agent_of_a_restarted_computer_is_lost_and_ends_a_wait() {
    for way in [Way::Restarted, Way::Restarts] {
        let world = World::new(&["Desk", "Laptop"]);
        let there = world.start("Laptop", "work").await;
        let gone = world.start("Desk", "work").await;
        world.net.set(0, way);
        let (waited, took) = world.wait(&[&there, &gone], 45).await;
        assert_eq!((took, ids(&waited, "lost")), (Duration::ZERO, vec![gone.clone()]), "{way:?}");
        assert_eq!(ids(&waited, "working"), [there]);
        let words = world.call("mesh_stop", json!({"agent": gone})).await.unwrap_err();
        assert!(words.contains("An agent ends with the Eileen that ran it"), "{words}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_list_waits_ten_seconds_for_a_silent_computer_and_shows_the_others() {
    let world = World::new(&["Desk", "Laptop", "Mac"]);
    let agents = [world.start("Desk", "one").await, world.start("Laptop", "work").await];
    world.net.set(0, Way::Silent);
    world.net.set(2, Way::Away);
    let asked = Instant::now();
    let list = world.call("mesh_list", json!({})).await.unwrap();
    assert_eq!(asked.elapsed(), SECOND * 10);
    let shown = |computer: usize| {
        let one = &list["machines"][computer];
        (one["up"].clone(), one["why"].clone(), one["agents"][0]["agent"].clone())
    };
    let (silent, none) = (json!("that computer gave no answer in time"), json!(null));
    assert_eq!(shown(0), (json!(true), silent, none.clone()));
    assert_eq!(shown(1), (json!(true), none.clone(), agents[1].clone()));
    assert_eq!(shown(2), (json!(false), json!("asleep"), none));
    let asked = world.net.computers.iter().map(|one| one.asked.lock().unwrap().len());
    assert_eq!(asked.collect::<Vec<_>>(), [3, 3, 0], "one that is away is not asked");

    // All are asked at the same time.
    let world = World::new(&["Desk", "Laptop"]);
    world.net.set(0, Way::Late(6));
    world.net.set(1, Way::Late(6));
    let asked = Instant::now();
    let list = world.call("mesh_list", json!({})).await.unwrap();
    assert_eq!(asked.elapsed(), SECOND * 6);
    let whys = [0, 1].map(|computer| &list["machines"][computer]["why"]);
    assert_eq!(whys, [&json!(null); 2]);
}

#[tokio::test(start_paused = true)]
async fn a_start_that_cannot_learn_what_its_computer_offers_starts_nothing() {
    let world = World::new(&["Desk"]);
    let start = json!({"machine": "Desk", "name": "player", "task": "one"});
    for (way, takes) in [(Way::Silent, 10), (Way::Garbled, 0)] {
        world.net.set(0, way);
        let asked = Instant::now();
        let words = world.call("mesh_start", start.clone()).await.unwrap_err();
        assert_eq!(asked.elapsed(), SECOND * takes, "{way:?}");
        assert!(words.contains("Nothing was started"), "{way:?}: {words}");
    }
    world.net.set(0, Way::Bare);
    let words = world.call("mesh_start", start).await.unwrap_err();
    assert!(words.starts_with("\"Desk\" can start no agent now"), "{words}");
    assert_eq!(world.net.asked(0, name::START).len(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_lost_agent_may_be_on_a_computer_that_could_not_be_asked() {
    let world = World::new(&["Desk", "Laptop", "laptop ", "new Tablet"]);
    let stop = async || world.call("mesh_stop", json!({"agent": nobody()})).await.unwrap_err();
    let words = stop().await;
    assert!(
        words.starts_with("No computer has the agent"),
        "never linked, never given one: {words}"
    );
    world.net.set(0, Way::Away);
    let words = stop().await;
    assert!(words.starts_with("No computer that could be asked has the agent"), "{words}");
    assert!(words.contains("It may be on one that could not: \"Desk\"."), "{words}");
    // A name that two have would not say which one it is.
    world.net.set(0, Way::There);
    world.net.set(1, Way::Silent);
    let words = stop().await;
    let id = MachineId::from_random([1; 16]);
    assert!(words.contains(&format!("could not: \"{id}\".")), "{words}");
}

#[tokio::test(start_paused = true)]
async fn every_call_ends_in_time_with_words_whatever_a_computer_does() {
    let ways = [Way::Away, Way::Busy, Way::Silent, Way::Mute, Way::Garbled];
    for way in ways.into_iter().chain([9, 40, 46, 100].map(Way::Late)) {
        for known in [true, false] {
            let mut world = World::new(&["Desk"]);
            let agent = world.start("Desk", "work").await;
            if !known {
                world = world.another();
            }
            world.net.set(0, way);
            for (tool, args) in [
                ("mesh_wait", json!({"agents": [agent], "within_s": 30})),
                ("mesh_recap", json!({"agent": agent})),
                ("mesh_read", json!({"agent": agent})),
                ("mesh_answer", json!({"agent": agent, "question": 1, "answers": ["a"]})),
                ("mesh_tell", json!({"agent": agent, "text": "more"})),
                ("mesh_interrupt", json!({"agent": agent})),
                ("mesh_start", json!({"machine": "Desk", "name": "player", "task": "one"})),
                ("mesh_stop", json!({"agent": agent})),
            ] {
                match world.call(tool, args).await {
                    // It is neither ready nor lost: nobody can say how it is.
                    Ok(waited) if tool == "mesh_wait" => {
                        assert_eq!(ids(&waited, "away"), from_ref(&agent), "{way:?}: {waited}");
                    }
                    Ok(answer) => assert!(matches!(way, Way::Late(9..=46)), "{way:?}: {answer}"),
                    Err(words) => assert!(words.contains("\"Desk\""), "{tool} {way:?}: {words}"),
                }
            }
            let list = world.call("mesh_list", json!({})).await.unwrap();
            let in_time = way == Way::Late(9);
            assert_eq!(list["machines"][0]["why"].is_null(), in_time, "{way:?}: {list}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_call_that_makes_no_sense_says_what_is_wrong() {
    let world = World::new(&["Desk"]);
    let agent = world.start("Desk", "one").await;
    let start = json!({"machine": "Desk", "route": "gemini", "name": "a", "task": "b"});
    let many: Vec<_> = (1..=17).map(|number| AgentId::from_parts(1, number)).collect();
    for (tool, args, says) in [
        ("mesh_start", json!({"machine": "Desk", "name": "a"}), "missing field `task`"),
        ("mesh_start", start, "mesh_list shows what it can start"),
        ("mesh_start", json!({"machine": "Desk", "name": "a", "task": " \n"}), "task is empty"),
        ("mesh_tell", json!({"agent": agent, "text": ""}), "text is empty"),
        ("mesh_tell", json!({"agent": "Desk", "text": "a"}), "\"Desk\" is not the id of an agent"),
        ("mesh_stop", json!({"agent": 7}), "mesh_list shows each agent with its id"),
        ("mesh_wait", json!({"agents": [agent, "Desk"]}), "\"Desk\" is not the id of an agent"),
        ("mesh_wait", json!({"agents": []}), "waits for 1 to 16 agents"),
        ("mesh_wait", json!({"agents": many}), "waits for 1 to 16 agents"),
        ("mesh_wait", json!({"agents": vec![nobody(); 3], "within_s": -1}), "invalid value"),
        ("mesh_answer", json!({"agent": agent, "question": 1, "answers": ["a"]}), "mesh_recap"),
    ] {
        let words = world.call(tool, args).await.unwrap_err();
        assert!(words.contains(says), "{words}");
    }
    let long = json!({"agent": agent, "question": "x".repeat(9_000), "answers": ["a"]});
    let words = world.call("mesh_answer", long).await.unwrap_err();
    assert!((400..500).contains(&words.len()), "a wrong value is not given back whole: {words}");
    let none = world.tools.call("mesh_dance", &Untrusted::new(json!({}))).await;
    assert!(none.is_error && none.output.is_none());
    let [Content::Text(text)] = none.content.as_slice() else { panic!("{none:?}") };
    assert_eq!(text.get(), "There is no such tool.");
}

#[tokio::test(start_paused = true)]
async fn an_argument_that_a_tool_does_not_take_is_refused_by_its_name() {
    let world = World::new(&["Desk"]);
    for spec in specs().unwrap() {
        let tool = spec.name.as_str();
        let words = world.call(tool, json!({"dir": "/home/me"})).await.unwrap_err();
        let takes = words.strip_prefix("This tool does not take \"dir\". It takes ");
        let takes = takes.and_then(|takes| takes.strip_suffix('.')).unwrap_or(&words);
        let takes: BTreeSet<_> = takes.split(", ").collect();
        let shown = spec.input_schema["properties"].as_object().unwrap();
        assert_eq!(takes, shown.keys().map(String::as_str).collect(), "{tool}");
    }
    let start = json!({"machine": "Desk", "name": "a", "task": "b", "dir": "/a", "title": "c"});
    let words = world.call("mesh_start", start).await.unwrap_err();
    assert!(words.contains("does not take \"dir\", \"title\"."), "{words}");
    assert_eq!(world.count().await, [0]);
}
