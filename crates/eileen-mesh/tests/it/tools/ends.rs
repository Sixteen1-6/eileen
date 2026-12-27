//! What an interrupt and a stop say when the end of the turn or of the agent was not seen, and what
//! the same call does then.

use super::*;

/// An agent on Desk whose turn takes so many seconds to end, and that has a message waiting.
async fn busy(world: &World, seconds: u64) -> Value {
    let agent = world.start("Desk", &format!("work {seconds}")).await;
    world.call("mesh_tell", json!({"agent": agent, "text": "work"})).await.unwrap();
    agent
}

/// Lets the computer fare in another way a second from now.
async fn soon(world: &World, way: Way) {
    sleep(SECOND).await;
    world.net.set(0, way);
}

#[tokio::test(start_paused = true)]
async fn an_interrupt_made_again_since_no_end_was_seen_asks_about_the_same_turn() {
    // The end comes while the second call waits, just before it, or long before.
    for (pause, takes) in [(0, 3), (5, 0), (200, 0)] {
        let world = World::new(&["Desk"]);
        let agent = busy(&world, 15).await;
        let interrupt = async || {
            let asked = Instant::now();
            let one = json!({"agent": agent});
            let (agent, beside) = world.hear("mesh_interrupt", one).await.unwrap();
            (agent["state"].clone(), asked.elapsed(), beside)
        };
        let words = "The agent was told to end its turn. The end was not seen yet. Call again within \
                     five minutes to ask about the same turn.";
        let unseen = (json!("working"), SECOND * 12, Some(words.to_owned()));
        assert_eq!(interrupt().await, unseen);

        sleep(SECOND * pause).await;
        let words = "That turn is over. The agent is at its next message now, and another call would \
                     end that.";
        let over = (json!("working"), SECOND * takes, Some(words.to_owned()));
        assert_eq!(interrupt().await, over, "{pause} s later");
        let heard = world.heard_and_said(&agent).await;
        assert_eq!(heard, ["work 15", "work", "interrupted"], "the message that waited is spared");

        assert_eq!(interrupt().await, (json!("idle"), Duration::ZERO, None), "the next one is new");
        assert_eq!(world.heard_and_said(&agent).await.len(), 4);
    }
}

#[tokio::test(start_paused = true)]
async fn an_interrupt_whose_computer_went_away_before_the_end_says_so_and_can_be_made_again() {
    for (way, why) in [
        (Way::Away, "that computer cannot be reached: asleep"),
        (Way::Busy, "busy: too many requests are open"),
    ] {
        let world = World::new(&["Desk"]);
        let agent = busy(&world, 5).await;
        world.later().await;
        let one = json!({"agent": agent});
        let (interrupted, ()) =
            tokio::join!(world.hear("mesh_interrupt", one.clone()), soon(&world, way));
        let (last, beside) = interrupted.unwrap();
        assert_eq!(last["state"], "working", "as it was then");
        let words = format!(
            "The agent was told to end its turn. The end was not seen: asking \"Desk\" came to \
             nothing ({why:?}), so this is the agent as it was just before. Call again within five \
             minutes to ask about the same turn."
        );
        assert_eq!(beside.unwrap(), words);

        sleep(SECOND * 10).await;
        world.net.set(0, Way::There);
        world.call("mesh_interrupt", one).await.unwrap();
        let heard = world.heard_and_said(&agent).await;
        assert_eq!(heard, ["work 5", "work", "interrupted"], "{way:?}: the next message is spared");
    }
}

#[tokio::test(start_paused = true)]
async fn an_interrupt_that_was_made_again_does_not_stand_in_the_way_of_the_next() {
    let world = World::new(&["Desk"]);
    let agent = busy(&world, 40).await;
    let interrupt = async || world.hear("mesh_interrupt", json!({"agent": agent})).await.unwrap();
    interrupt().await;
    let (still, beside) = interrupt().await;
    assert_eq!(still["state"], "working");
    let words = "This call and the one before count as one: the agent was told once to end its \
                 turn. The end was not seen yet. The next call is a new one, and ends what the \
                 agent works on then.";
    assert_eq!(beside.unwrap(), words);
    interrupt().await;
    let made = world.net.asked(0, name::INTERRUPT);
    let [first, second, third] = [0, 1, 2].map(|at| &made[at]["input"]);
    assert!(first == second && second != third, "{made:?}");
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_asked_something_is_shown_once_its_question_is_withdrawn() {
    let world = World::new(&["Desk"]);
    let agent = world.start("Desk", "ask Which colour?").await;
    assert_eq!(world.later().await["state"], "asks_you");
    let (rests, beside) = world.hear("mesh_interrupt", json!({"agent": agent})).await.unwrap();
    assert_eq!((&rests["state"], &rests["asks"], beside), (&json!("idle"), &json!(null), None));
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_is_gone_before_it_ended_is_not_said_to_work() {
    for (tool, task) in [("mesh_interrupt", "work 9"), ("mesh_stop", "linger 9")] {
        for (way, says) in [
            (Way::Restarted, "An agent ends with the Eileen that ran it"),
            (Way::Forgotten, "is not paired with this computer any more"),
        ] {
            let world = World::new(&["Desk"]);
            let agent = world.start("Desk", task).await;
            world.later().await;
            let (told, ()) =
                tokio::join!(world.call(tool, json!({"agent": agent})), soon(&world, way));
            let words = told.unwrap_err();
            assert!(words.contains(says), "{tool} {way:?}: {words}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_stop_whose_computer_went_away_before_the_end_says_so() {
    let world = World::new(&["Desk"]);
    let agent = world.start("Desk", "linger 5").await;
    world.later().await;
    let one = json!({"agent": agent});
    let (stopped, ()) = tokio::join!(world.hear("mesh_stop", one.clone()), soon(&world, Way::Away));
    let (last, beside) = stopped.unwrap();
    assert_eq!(last["state"], "working", "as it was then");
    let beside = beside.unwrap();
    assert!(beside.starts_with("The agent was told to end. The end was not seen: "), "{beside}");
    assert!(beside.ends_with("Call again to see whether it has ended."), "{beside}");
    world.net.set(0, Way::There);
    let (stopped, beside) = world.hear("mesh_stop", one).await.unwrap();
    assert_eq!((&stopped["state"], beside), (&json!("ended"), None));
}
