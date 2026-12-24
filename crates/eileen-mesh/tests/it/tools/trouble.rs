//! What the tools do about computers and agents that fail them.

use std::slice::from_ref;

use eileen_contracts::ids::AgentId;

use super::*;

/// An id that no agent has.
fn nobody() -> Value {
    json!("agent_00000000000000000000000001")
}

#[tokio::test(start_paused = true)]
async fn an_agent_is_found_on_the_computer_that_has_it() {
    let world = World::new(&["Desk", "Laptop", "Mac"]);
    let agent = world.start("Laptop", "one").await;
    // Another Eileen, which started nothing.
    let after = World { tools: tools(&world.net, &world.clock), ..world };
    after.net.set(0, Way::Silent);
    let asked = Instant::now();
    let told = after.call("mesh_tell", json!({"agent": agent, "text": "two"})).await.unwrap();
    assert_eq!(told["machine"], "Laptop");
    assert_eq!(asked.elapsed(), SECOND * 10, "one that keeps silent does not take all the time");
    let asked = Instant::now();
    after.call("mesh_stop", json!({"agent": agent})).await.unwrap();
    assert_eq!(asked.elapsed(), Duration::ZERO, "it is known now where the agent is");

    let lost = after.call("mesh_stop", json!({"agent": nobody()})).await.unwrap_err();
    assert!(lost.contains("cannot be asked now: \"Desk\""), "{lost}");
    after.net.set(0, Way::There);
    let lost = after.call("mesh_stop", json!({"agent": nobody()})).await.unwrap_err();
    assert!(lost.starts_with("No computer has the agent") && !lost.contains("Desk"), "{lost}");
}

#[tokio::test(start_paused = true)]
async fn a_computer_cannot_pass_off_an_agent_of_another_ones_as_its_own() {
    let world = World::new(&["Desk", "Laptop"]);
    let agent = world.start("Desk", "one").await;
    let id: AgentId = serde_json::from_value(agent.clone()).unwrap();
    let (route, laptop) = (Route::CLAUDE, MachineId::from_random([1; 16]));
    let [label, folder, task] = ["claimed", "", "two"].map(str::to_owned);
    let claims = StartAgent { agent: id, route, label, folder, model: None, task };
    Carried(world.net.clone()).start(&laptop, claims).await.unwrap();

    let tell = json!({"agent": agent, "text": "more"});
    let told = world.call("mesh_tell", tell.clone()).await.unwrap();
    assert_eq!((&told["machine"], &told["name"]), (&json!("Desk"), &json!("player")));
    // Another Eileen has only their word for it.
    let after = World { tools: tools(&world.net, &world.clock), ..world };
    let two = after.call("mesh_tell", tell).await.unwrap_err();
    assert!(two.starts_with("Two computers say that they have the agent"), "{two}");
    let two = after.call("mesh_wait", json!({"agents": [agent]})).await.unwrap_err();
    assert!(two.starts_with("Two computers say that they have the agent"), "{two}");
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
    let after = World { tools: tools(&world.net, &world.clock), ..world };
    let words = after.call("mesh_tell", tell).await.unwrap_err();
    assert!(words.starts_with("No computer has the agent"), "{words}");
    let (waited, took) = after.wait(&[&agent], 45).await;
    assert_eq!((took, ids(&waited, "lost")), (Duration::ZERO, vec![agent]));
}

#[tokio::test(start_paused = true)]
async fn an_agent_of_a_restarted_computer_is_lost_and_ends_a_wait() {
    let world = World::new(&["Desk", "Laptop"]);
    let there = world.start("Laptop", "work").await;
    let gone = world.start("Desk", "work").await;
    world.net.set(0, Way::Restarted);
    let (waited, took) = world.wait(&[&there, &gone], 45).await;
    assert_eq!((took, ids(&waited, "lost")), (Duration::ZERO, vec![gone.clone()]));
    assert_eq!(ids(&waited, "working"), [there]);
    let words = world.call("mesh_stop", json!({"agent": gone})).await.unwrap_err();
    assert!(words.contains("An agent ends with the Eileen that ran it"), "{words}");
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
    let asked = world.net.computers.iter().map(|one| one.asked.load(Ordering::Relaxed));
    assert_eq!(asked.collect::<Vec<_>>(), [3, 3, 0], "one that is away is not asked");
}

#[tokio::test(start_paused = true)]
async fn every_call_ends_in_time_with_words_whatever_a_computer_does() {
    let ways = [Way::Away, Way::Silent, Way::Mute, Way::Late(9), Way::Late(40), Way::Late(100)];
    for way in ways.into_iter().chain([Way::Garbled]) {
        for known in [true, false] {
            let mut world = World::new(&["Desk"]);
            let agent = world.start("Desk", "work").await;
            if !known {
                world.tools = tools(&world.net, &world.clock);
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
                    Ok(answer) => assert!(matches!(way, Way::Late(9 | 40)), "{way:?}: {answer}"),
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
    for (tool, args, says) in [
        ("mesh_start", json!({"machine": "Desk", "name": "a"}), "missing field `task`"),
        ("mesh_start", start, "mesh_list shows what it can start"),
        ("mesh_wait", json!({"agents": []}), "name 1 to 16 agents"),
        ("mesh_wait", json!({"agents": vec![nobody(); 3], "within_s": -1}), "invalid value"),
        ("mesh_tell", json!({"agent": "Desk", "text": "a"}), "expected the prefix `agent_`"),
        ("mesh_answer", json!({"agent": agent, "question": 1, "answers": ["a"]}), "mesh_recap"),
    ] {
        let words = world.call(tool, args).await.unwrap_err();
        assert!(words.contains(says), "{words}");
    }
    let none = world.tools.call("mesh_dance", &Untrusted::new(json!({}))).await;
    assert!(none.is_error && none.output.is_none());
    let [Content::Text(text)] = none.content.as_slice() else { panic!("{none:?}") };
    assert_eq!(text.get(), "There is no such tool.");
}
