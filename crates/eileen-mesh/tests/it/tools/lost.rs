//! Calls whose answer was lost: what their caller is told, and what the same call does then.

use super::*;

fn start(machine: &str) -> Value {
    json!({"machine": machine, "route": "claude", "name": "player", "task": "one"})
}

#[tokio::test(start_paused = true)]
async fn a_lost_call_is_kept_until_its_caller_knows_what_came_of_it() {
    for then in [Way::Away, Way::Busy, Way::Garbled, Way::Mute, Way::Silent] {
        let world = World::new(&["Desk"]);
        // It is carried out, but nobody hears so, and the next time nothing settles it either.
        let lose = async |tool: &str, args: &Value, did: &str| {
            for way in [Way::Mute, then] {
                world.net.set(0, way);
                let words = world.call(tool, args.clone()).await.unwrap_err();
                assert!(words.contains(did), "{way:?}: {words}");
            }
            world.net.set(0, Way::There);
            world.call(tool, args.clone()).await.unwrap()
        };
        let started = lose("mesh_start", &start("Desk"), "may have started the agent").await;
        assert_eq!(world.count().await, [1], "{then:?}: it took up the first");
        let tell = json!({"agent": started["agent"], "text": "two"});
        lose("mesh_tell", &tell, "may have given the agent the message").await;
        world.later().await;
        let interrupt = json!({"agent": started["agent"]});
        lose("mesh_interrupt", &interrupt, "may have interrupted the agent").await;
        let once = ["one", "did one", "two", "did two"];
        assert_eq!(world.heard_and_said(&started["agent"]).await, once, "{then:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_counts_for_a_lost_call_too_says_so() {
    let world = World::new(&["Desk"]);
    let agent = world.start("Desk", "work").await;
    // The longest an agent can be named, since the words need some of the room.
    let long = json!({
        "machine": "Desk", "route": "claude", "name": "n".repeat(1_000), "task": "one",
        "folder": "\\".repeat(1_000),
    });
    let tell = json!({"agent": agent, "text": "continue"});
    for (tool, args, once) in [
        ("mesh_start", long, "both mean this agent. The next equal call starts another."),
        ("mesh_tell", tell, "the agent gets the message once. The next equal call gives it again."),
    ] {
        // Its caller gave up, so nobody ever saw its error.
        world.net.set(0, Way::Mute);
        let given_up = timeout(SECOND, world.call(tool, args.clone())).await;
        assert!(given_up.is_err());
        world.net.set(0, Way::There);
        let (_, beside) = world.hear(tool, args.clone()).await.unwrap();
        let words = format!(
            "An equal call was made shortly before this one and had no answer, so the two count as \
             one: {once}"
        );
        assert_eq!(beside, Some(words));
        let (_, beside) = world.hear(tool, args).await.unwrap();
        assert_eq!(beside, None, "{tool}: this one is new");
    }
    assert_eq!(world.count().await, [3], "work, and two of the three starts");
}

#[tokio::test(start_paused = true)]
async fn a_call_that_its_computer_never_took_did_nothing_and_does_not_say_otherwise() {
    let world = World::new(&["Desk"]);
    for way in [Way::Away, Way::Busy] {
        world.net.set(0, way);
        for _ in 0..3 {
            let words = world.call("mesh_start", start("Desk")).await.unwrap_err();
            assert!(!words.contains("may have"), "{way:?}: {words}");
        }
    }
    world.net.set(0, Way::There);
    for _ in 0..3 {
        world.call("mesh_start", start("Desk")).await.unwrap();
    }
    assert_eq!(world.count().await, [3]);
}

#[tokio::test(start_paused = true)]
async fn the_same_words_to_another_computer_are_a_call_of_their_own() {
    // While only one of the two is paired, a name that fits both means that one.
    let world = World::new(&["Desk", "desk "]);
    world.net.set(0, Way::Mute);
    world.net.set(1, Way::Forgotten);
    world.call("mesh_start", start("DESK")).await.unwrap_err();
    world.net.set(0, Way::Forgotten);
    world.net.set(1, Way::There);
    let other = world.call("mesh_start", start("DESK")).await.unwrap();
    world.net.set(0, Way::There);
    let list = world.call("mesh_list", json!({})).await.unwrap();
    let [first, second] = [0, 1].map(|at| &list["machines"][at]["agents"][0]["agent"]);
    assert_eq!(second, &other["agent"]);
    assert_ne!(first, second, "two computers never have one agent");
}

#[tokio::test(start_paused = true)]
async fn a_call_that_cannot_be_made_yet_is_still_taken_up_by_the_next() {
    let world = World::new(&["Desk"]);
    let agent = world.start("Desk", "work").await;
    for (tool, asks, args) in [
        ("mesh_start", name::START, start("Desk")),
        ("mesh_tell", name::TELL, json!({"agent": agent, "text": "two"})),
        ("mesh_interrupt", name::INTERRUPT, json!({"agent": agent})),
    ] {
        world.net.set(0, Way::Mute);
        world.call(tool, args.clone()).await.unwrap_err();
        world.net.set(0, Way::There);
        world.net.hide(true);
        let words = world.call(tool, args.clone()).await.unwrap_err();
        assert!(words.contains("cannot be read now"), "{tool}: {words}");
        world.net.hide(false);
        world.call(tool, args).await.unwrap();
        let made = world.net.asked(0, asks);
        assert_eq!(made[made.len() - 2], made[made.len() - 1], "{tool}: with the id it had");
    }
}

#[tokio::test(start_paused = true)]
async fn an_answer_and_a_stop_can_be_made_again() {
    let world = World::new(&["Desk"]);
    let agent = world.start("Desk", "ask Which colour?").await;
    let question = world.later().await["asks"].clone();
    let answer = json!({"agent": agent, "question": question, "answers": ["blue"]});
    for (tool, args, did) in [
        ("mesh_answer", answer, "It may have given the agent the answer."),
        ("mesh_stop", json!({"agent": agent}), "It may have stopped the agent."),
    ] {
        world.net.set(0, Way::Mute);
        let words = world.call(tool, args.clone()).await.unwrap_err();
        assert!(words.contains(did) && words.contains("Make this same call again"), "{words}");
        world.net.set(0, Way::There);
        world.call(tool, args).await.unwrap();
        world.later().await;
    }
    assert_eq!(world.heard_and_said(&agent).await, ["ask Which colour?", "blue"]);
    assert_eq!(world.later().await["state"], "ended");
}

#[tokio::test(start_paused = true)]
async fn an_interrupt_that_is_made_again_ends_no_turn_twice() {
    let world = World::new(&["Desk"]);
    let agent = world.start("Desk", "work").await;
    let one = json!({"agent": agent});
    world.net.set(0, Way::Mute);
    let words = world.call("mesh_interrupt", one.clone()).await.unwrap_err();
    assert!(words.contains("may have interrupted the agent"), "{words}");
    world.net.set(0, Way::There);
    world.call("mesh_tell", json!({"agent": agent, "text": "work"})).await.unwrap();

    let again = world.call("mesh_interrupt", one.clone()).await.unwrap();
    assert_eq!(again["state"], "working", "the work it was given since");
    assert_eq!(world.heard_and_said(&agent).await, ["work", "interrupted", "work"]);
    // That was answered, so the same words are meant again.
    let next = world.call("mesh_interrupt", one).await.unwrap();
    assert_eq!(next["state"], "idle");
    let heard = world.heard_and_said(&agent).await;
    assert_eq!(heard, ["work", "interrupted", "work", "interrupted"]);
}

#[tokio::test(start_paused = true)]
async fn an_interrupt_given_up_before_the_turn_was_over_is_the_same_one_too() {
    let world = World::new(&["Desk"]);
    let agent = world.start("Desk", "work 5").await;
    let one = json!({"agent": agent});
    let given_up = timeout(SECOND, world.call("mesh_interrupt", one.clone())).await;
    assert!(given_up.is_err(), "the turn takes five seconds to end");
    world.call("mesh_tell", json!({"agent": agent, "text": "work"})).await.unwrap();
    sleep(SECOND * 10).await;
    world.call("mesh_interrupt", one).await.unwrap();
    assert_eq!(world.heard_and_said(&agent).await, ["work 5", "work", "interrupted"]);
}

#[tokio::test(start_paused = true)]
async fn a_lost_start_is_the_same_call_however_its_computer_is_named_the_next_time() {
    let world = World::new(&["Desk"]);
    let id = MachineId::from_random([0; 16]);
    for asked in ["Desk", " desk", id.as_str()] {
        world.net.set(0, Way::Mute);
        world.call("mesh_start", start("DESK")).await.unwrap_err();
        world.net.set(0, Way::There);
        world.call("mesh_start", start(asked)).await.unwrap();
        let made = world.net.asked(0, name::START);
        assert_eq!(made[made.len() - 2], made[made.len() - 1], "{asked}: with the id it had");
    }
    assert_eq!(world.count().await, [3]);
}

#[tokio::test(start_paused = true)]
async fn whoever_means_a_lost_call_twice_words_it_otherwise() {
    let world = World::new(&["Desk"]);
    world.net.set(0, Way::Mute);
    let words = world.call("mesh_start", start("Desk")).await.unwrap_err();
    assert!(words.contains("For a second one, give it another name."), "{words}");
    world.net.set(0, Way::There);
    let named = json!({"machine": "Desk", "route": "claude", "name": "second", "task": "one"});
    let second = world.call("mesh_start", named).await.unwrap();
    assert_eq!(world.count().await, [2]);

    let agent = &second["agent"];
    let tell =
        async |text: &str| world.call("mesh_tell", json!({"agent": agent, "text": text})).await;
    world.net.set(0, Way::Mute);
    let words = tell("go on").await.unwrap_err();
    assert!(words.contains("To say it twice, word it otherwise."), "{words}");
    world.net.set(0, Way::There);
    tell("go on, once more").await.unwrap();
    tell("go on").await.unwrap();
    world.later().await;
    let heard = world.heard_and_said(agent).await;
    let heard: Vec<_> = heard.iter().filter(|words| words.starts_with("go on")).collect();
    assert_eq!(heard, ["go on", "go on, once more"], "the lost one was heard, and once");
}

#[tokio::test(start_paused = true)]
async fn a_lost_start_whose_agent_has_ended_since_is_not_shown_as_a_new_agent() {
    let world = World::new(&["Desk"]);
    world.net.set(0, Way::Mute);
    world.call("mesh_start", start("Desk")).await.unwrap_err();
    world.net.set(0, Way::There);
    let first = world.later().await["agent"].clone();
    world.call("mesh_stop", json!({"agent": first})).await.unwrap();
    let words = world.call("mesh_start", start("Desk")).await.unwrap_err();
    let expected = format!(
        "The call before this one started the agent {} on \"Desk\", and it has ended since. \
         mesh_recap shows what it did. Call again to start another.",
        first.as_str().unwrap()
    );
    assert_eq!(words, expected);
    let second = world.call("mesh_start", start("Desk")).await.unwrap();
    assert_eq!(second["state"], "starting");
    assert_ne!(second["agent"], first);
    assert_eq!(world.count().await, [2]);
}

#[tokio::test(start_paused = true)]
async fn a_call_made_again_while_the_first_still_waits_is_the_same_one() {
    // Nobody tells a tool that its caller gave up, so the first of the two runs on.
    let world = World::new(&["Desk"]);
    let twice = async |tool: &str, args: Value| {
        world.net.set(0, Way::Late(20));
        let again = async {
            sleep(SECOND * 5).await;
            world.call(tool, args.clone()).await
        };
        let (first, again) = tokio::join!(world.call(tool, args.clone()), again);
        world.net.set(0, Way::There);
        (first.unwrap(), again.unwrap())
    };
    let (first, again) = twice("mesh_start", start("Desk")).await;
    assert_eq!(first["agent"], again["agent"]);
    assert_eq!(world.count().await, [1], "one agent was wanted");
    let agent = &first["agent"];
    twice("mesh_tell", json!({"agent": agent, "text": "work"})).await;
    twice("mesh_interrupt", json!({"agent": agent})).await;
    let heard = world.heard_and_said(agent).await;
    assert_eq!(heard, ["one", "did one", "work", "interrupted"]);
    let made = world.net.asked(0, name::INTERRUPT);
    assert_eq!(made[0], made[1], "with one id");

    // Both were answered, so the same words are meant anew.
    for agents in 2..=4 {
        world.call("mesh_start", start("Desk")).await.unwrap();
        assert_eq!(world.count().await, [agents], "one after the other");
    }
}
