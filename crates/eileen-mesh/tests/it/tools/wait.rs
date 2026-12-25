//! What `mesh_wait` gives of agents that work, ask, end or cannot be reached, on several computers.

use std::slice::from_ref;

use super::*;

#[tokio::test(start_paused = true)]
async fn the_first_agent_that_is_ready_ends_a_wait() {
    let world = World::new(&["Desk", "Laptop"]);
    let slow = world.start("Desk", "take 30").await;
    let fast = world.start("Laptop", "take 20").await;
    let long = world.start("Laptop", "work").await;
    let (waited, took) = world.wait(&[&long, &slow, &fast], 45).await;
    assert_eq!(took, SECOND * 20);
    assert_eq!(ids(&waited, "ready"), from_ref(&fast));
    assert_eq!(waited["ready"][0]["said"], "took 20");
    assert_eq!(ids(&waited, "working"), [long.clone(), slow.clone()], "as they were named");
    let (_, took) = world.wait(&[&slow, &fast], 45).await;
    assert_eq!(took, Duration::ZERO, "one is still ready");
    let (waited, took) = world.wait(&[&slow, &long, &slow], 45).await;
    assert_eq!((took, ids(&waited, "ready")), (SECOND * 10, vec![slow]), "named twice, told once");
}

#[tokio::test(start_paused = true)]
async fn a_wait_lasts_as_long_as_it_was_asked_to() {
    let world = World::new(&["Desk"]);
    let agent = world.start("Desk", "work").await;
    for (within_s, takes) in [(Some(0), 0), (Some(7), 7), (None, 45), (Some(5_000), 1_500)] {
        let asked = Instant::now();
        let args = json!({"agents": [agent], "within_s": within_s});
        let waited = world.call("mesh_wait", args).await.unwrap();
        assert_eq!(asked.elapsed(), SECOND * takes, "{within_s:?}");
        assert_eq!(ids(&waited, "working"), from_ref(&agent), "{within_s:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_wait_tells_apart_who_is_away_and_who_is_lost() {
    let world = World::new(&["Desk", "Laptop"]);
    let works = world.start("Desk", "work").await;
    let away = world.start("Laptop", "work").await;
    let nobody = nobody();
    world.net.set(1, Way::Away);
    let (waited, took) = world.wait(&[&works, &away, &nobody], 45).await;
    assert_eq!(took, SECOND * 45, "the one nobody knows may be on the computer that is away");
    assert_eq!((ids(&waited, "working"), ids(&waited, "lost")), (vec![works.clone()], vec![]));
    assert_eq!(ids(&waited, "away"), [away.clone(), nobody.clone()]);
    let [one, other] = [&waited["away"][0], &waited["away"][1]];
    assert_eq!(one["machine"], "Laptop");
    assert!(one["why"].as_str().unwrap().contains("asleep"), "{one}");
    assert_eq!(other["machine"], json!(null));
    assert!(other["why"].as_str().unwrap().ends_with(": \"Laptop\""), "{other}");

    world.net.set(1, Way::There);
    let (waited, took) = world.wait(&[&works, &away, &nobody], 45).await;
    assert_eq!(took, Duration::ZERO, "every computer was asked for it");
    assert_eq!((ids(&waited, "working"), ids(&waited, "lost")), (vec![works, away], vec![nobody]));
}

#[tokio::test(start_paused = true)]
async fn what_a_computer_says_when_it_refuses_a_look_stands_in_quotes() {
    let world = World::new(&["Desk"]);
    let agent = world.start("Desk", "work").await;
    world.net.set(0, Way::Refuses);
    let (waited, _) = world.wait(&[&agent], 0).await;
    let why = r#"the request was refused, in these words: "no agents here""#;
    assert_eq!(waited["away"][0]["why"], why);
}

#[tokio::test(start_paused = true)]
async fn the_computers_that_an_agent_may_be_on_are_named_in_whole_quotes() {
    let long: Vec<_> = (90..95).map(|length| "\"".repeat(length)).collect();
    let labels: Vec<_> = ["Desk"].into_iter().chain(long.iter().map(String::as_str)).collect();
    let world = World::new(&labels);
    for computer in 0..labels.len() {
        world.net.set(computer, Way::Away);
    }
    let (waited, _) = world.wait(&[&nobody()], 0).await;
    let why = waited["away"][0]["why"].as_str().unwrap();
    let names = why.strip_prefix("it may be on one that cannot be asked now: ").unwrap();
    let names: Vec<_> = names.split(", ").collect();
    let [desk, first, "…", last] = names.as_slice() else { panic!("{why}") };
    assert_eq!(*desk, "\"Desk\"");
    for name in [first, last] {
        // A quote in a name is written with a backslash, here as in JSON.
        let name: String = serde_json::from_str(name).unwrap();
        let [start, end] = [name.starts_with("\"\""), name.ends_with("\"\"")];
        assert!(start && name.contains('…') && end, "{why}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_agent_is_found_again_once_its_computer_is_back() {
    let world = World::new(&["Desk", "Laptop"]);
    let agent = world.start("Laptop", "take 60").await;
    // The Eileen that started it, and another one, which has to look for it.
    let after = world.another();
    world.net.set(1, Way::Away);
    let back = async {
        sleep(SECOND * 25).await;
        world.net.set(1, Way::There);
    };
    let agents = [&agent];
    let (knew, found, ()) = tokio::join!(world.wait(&agents, 300), after.wait(&agents, 300), back);
    for (waited, took) in [knew, found] {
        assert_eq!((took, ids(&waited, "ready")), (SECOND * 60, vec![agent.clone()]));
    }
}

#[tokio::test(start_paused = true)]
async fn a_silent_computer_costs_the_others_nothing() {
    let world = World::new(&["Desk", "Laptop"]);
    let silent = world.start("Desk", "work").await;
    let fast = world.start("Laptop", "take 20").await;
    world.net.set(0, Way::Silent);
    let (waited, took) = world.wait(&[&silent, &fast], 45).await;
    assert_eq!(took, SECOND * 25, "one look more of 5 s at each");
    assert_eq!((ids(&waited, "ready"), ids(&waited, "away")), (vec![fast], vec![silent]));
    assert!(waited["away"][0]["why"].as_str().unwrap().contains("no answer"), "{waited}");
}

#[tokio::test(start_paused = true)]
async fn a_silent_computer_holds_up_the_search_for_an_agent_for_four_seconds() {
    let world = World::new(&["Desk", "Laptop"]);
    let agent = world.start("Laptop", "one").await;
    world.net.set(0, Way::Silent);
    // Another Eileen, which has to look for it.
    let after = world.another();
    let (waited, took) = after.wait(&[&agent], 0).await;
    assert_eq!((took, ids(&waited, "ready")), (SECOND * 4, vec![agent]));
    // It is looked for every ten seconds, but not when the wait would be over before the look is.
    let (waited, took) = after.wait(&[&nobody()], 45).await;
    assert_eq!((took, ids(&waited, "away")), (SECOND * 45, vec![nobody()]));
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_failed_or_ended_is_ready_too() {
    let world = World::new(&["Desk"]);
    let failed = world.start("Desk", "fail").await;
    let ended = world.start("Desk", "leave").await;
    let (waited, _) = world.wait(&[&failed, &ended], 45).await;
    assert_eq!(ids(&waited, "ready"), [failed, ended]);
    let [failed, ended] = [&waited["ready"][0], &waited["ready"][1]];
    assert_eq!((&failed["failed"], &failed["said"]), (&json!(true), &json!("did fail")));
    assert_eq!((&failed["agent"]["state"], &failed["ended"]), (&json!("idle"), &json!(null)));
    assert_eq!(
        (&ended["agent"]["state"], &ended["ended"], &ended["failed"]),
        (&json!("ended"), &json!("exited"), &json!(false))
    );
}

#[tokio::test(start_paused = true)]
async fn long_reports_share_what_the_short_ones_of_sixteen_agents_leave() {
    let world = World::new(&["Desk", "Laptop"]);
    let long = "tell everything ".repeat(800);
    let mut agents = Vec::new();
    for number in 0..16 {
        let task = if number % 4 == 0 { long.as_str() } else { "short" };
        agents.push(world.start(["Desk", "Laptop"][number % 2], task).await);
    }
    let (waited, _) = world.wait(&agents.iter().collect::<Vec<_>>(), 45).await;
    assert_eq!(ids(&waited, "ready"), agents);
    for (number, recap) in waited["ready"].as_array().unwrap().iter().enumerate() {
        let said = recap["said"].as_str().unwrap();
        if number % 4 == 0 {
            assert!(said.starts_with("did tell") && said.contains("left out"), "{said}");
            // Alike, each of the sixteen would have room for 1,000 characters.
            assert!(said.len() > 1_200, "{}", said.len());
        } else {
            assert_eq!((&recap["task"], said), (&json!("short"), "did short"));
        }
    }
}

#[tokio::test(start_paused = true)]
async fn sixteen_agents_with_long_names_all_have_their_place() {
    let [name, folder] = ["n".repeat(1_000), format!("/{}", "f".repeat(1_000))];
    let report = "tell everything ".repeat(800);
    // None of them is ready, or half of them are, each with much to tell.
    for (tasks, works) in [(["work", "work"], 16), (["work", &report], 8)] {
        let world = World::new(&["Desk"]);
        let mut agents = Vec::new();
        for task in tasks {
            let args = json!({"machine": "Desk", "name": name, "folder": folder, "task": task});
            for _ in 0..8 {
                let started = world.call("mesh_start", args.clone()).await.unwrap();
                agents.push(started["agent"].clone());
            }
        }
        let (waited, _) = world.wait(&agents.iter().collect::<Vec<_>>(), 1).await;
        assert_eq!(ids(&waited, "working"), agents[..works]);
        assert_eq!(ids(&waited, "ready"), agents[works..]);
    }
}

#[tokio::test(start_paused = true)]
async fn the_longest_wait_is_over_in_time_when_a_computer_falls_silent() {
    let world = World::new(&["Desk"]);
    let agent = world.start("Desk", "work").await;
    let falls_silent = async {
        sleep(SECOND * 1_499).await;
        world.net.set(0, Way::Silent);
    };
    let agents = [&agent];
    let ((waited, took), ()) = tokio::join!(world.wait(&agents, 1_500), falls_silent);
    assert_eq!((took, ids(&waited, "away")), (SECOND * 1_505, vec![agent.clone()]));
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_asks_is_ready_with_its_question() {
    let world = World::new(&["Desk"]);
    let agent = world.start("Desk", "ask Which colour?").await;
    let (waited, _) = world.wait(&[&agent], 45).await;
    let recap = &waited["ready"][0];
    let parts = json!([{"text": "Which colour?", "choices": ["red", "blue"]}]);
    assert_eq!(
        (&recap["agent"]["state"], &recap["question"]["parts"]),
        (&json!("asks_you"), &parts)
    );
    let number = recap["question"]["question"].clone();
    assert_eq!(recap["agent"]["asks"], number);
    let answer = json!({"agent": agent, "question": number, "answers": ["blue"]});
    world.call("mesh_answer", answer).await.unwrap();
    let (waited, _) = world.wait(&[&agent], 45).await;
    let recap = &waited["ready"][0];
    assert_eq!((&recap["said"], &recap["question"]), (&json!("blue"), &json!(null)));
}
