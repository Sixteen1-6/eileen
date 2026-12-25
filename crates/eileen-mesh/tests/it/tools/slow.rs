//! What `mesh_wait` makes of computers that are slow, that answer only some requests, or whose
//! answers cannot be read.

use super::*;

#[tokio::test(start_paused = true)]
async fn a_wait_with_nothing_to_tell_takes_all_its_time() {
    let world = World::new(&["Desk"]);
    let agent = world.start("Desk", "work").await;
    for way in [Way::Garbled, Way::Refuses, Way::Away] {
        world.net.set(0, way);
        // A short one has no time for a second look for an agent that nobody knows.
        for (agents, within_s) in
            [([&agent], 45), ([&agent], 3), ([&nobody()], 45), ([&nobody()], 10)]
        {
            let (waited, took) = world.wait(&agents, within_s).await;
            assert_eq!(took, SECOND * u32::try_from(within_s).unwrap(), "{way:?} {agents:?}");
            assert_eq!(ids(&waited, "away"), [agents[0].clone()], "{way:?}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn an_agent_is_heard_of_once_its_computer_can_be_read_again() {
    let world = World::new(&["Desk"]);
    let agent = world.start("Desk", "take 5").await;
    world.net.set(0, Way::Garbled);
    let back = async {
        sleep(SECOND * 15).await;
        world.net.set(0, Way::There);
    };
    let agents = [&agent];
    let ((waited, took), ()) = tokio::join!(world.wait(&agents, 45), back);
    assert_eq!((took, ids(&waited, "ready")), (SECOND * 20, vec![agent.clone()]), "every 10 s");
}

#[tokio::test(start_paused = true)]
async fn a_ready_agent_is_told_at_once_beside_one_that_cannot_be_read() {
    let world = World::new(&["Desk", "Laptop"]);
    let ready = world.start("Desk", "one").await;
    let other = world.start("Laptop", "one").await;
    world.later().await;
    world.net.set(1, Way::Garbled);
    for agents in [[&ready, &other], [&other, &ready]] {
        let (waited, took) = world.wait(&agents, 45).await;
        assert_eq!(took, Duration::ZERO, "{agents:?}");
        assert_eq!(
            (ids(&waited, "ready"), ids(&waited, "away")),
            (vec![ready.clone()], vec![other.clone()])
        );
    }
}

#[tokio::test(start_paused = true)]
async fn what_ended_a_wait_is_told_when_the_look_after_it_fails() {
    let world = World::new(&["Desk"]);
    // Both are done in the same moment.
    let agents = [world.start("Desk", "take 5").await, world.start("Desk", "take 5").await];
    let [one, two] = &agents;
    // Each answer takes longer than that look, and longer than the recaps have.
    world.net.set(0, Way::Late(6));
    let (waited, took) = world.wait(&[one, two], 120).await;
    assert_eq!((took, ids(&waited, "ready")), (SECOND * 16, agents.to_vec()));
    let recap = &waited["ready"][0];
    let nothing = (&json!(0), &recap["agent"]["last"]);
    assert_eq!((&recap["until"], &recap["older"]), nothing, "it could not be read");

    world.net.set(0, Way::There);
    world.net.only(0, name::LIST, Way::Silent);
    let (waited, took) = world.wait(&[one, two], 120).await;
    assert_eq!((took, ids(&waited, "ready")), (SECOND * 5, agents.to_vec()));
    assert_eq!(waited["ready"][1]["said"], "took 5");

    world.net.set(0, Way::Restarted);
    let (waited, took) = world.wait(&[one, two], 120).await;
    assert_eq!((took, ids(&waited, "lost")), (SECOND * 5, agents.to_vec()));
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_was_given_more_to_do_does_not_end_a_wait() {
    // After 2 s it is seen to be ready, after 3 s it is told more, and after 4 s it is looked at.
    for (within_s, part, said, takes) in [
        // Then come its turn, the look at it, the look at all and its recap.
        (120, "ready", json!("took 20"), 29),
        // Or the end of the wait, and a last look.
        (6, "working", json!(null), 8),
    ] {
        let world = World::new(&["Desk"]);
        let agent = world.start("Desk", "one").await;
        world.later().await;
        world.net.set(0, Way::Late(2));
        let more = async {
            sleep(SECOND).await;
            let tell = json!({"agent": agent, "text": "take 20"});
            world.call("mesh_tell", tell).await.unwrap();
        };
        let agents = [&agent];
        let ((waited, took), ()) = tokio::join!(world.wait(&agents, within_s), more);
        assert_eq!((took, ids(&waited, part)), (SECOND * takes, vec![agent.clone()]));
        assert_eq!(waited[part][0]["said"], said);
    }
}

#[tokio::test(start_paused = true)]
async fn a_wait_is_over_fourteen_seconds_after_its_time_whatever_keeps_silent() {
    let world = World::new(&["Desk", "Laptop"]);
    let ready = world.start("Desk", "one").await;
    let silent = world.start("Laptop", "one").await;
    world.later().await;
    // One computer says which agents it has and nothing more, and the other one nothing at all.
    world.net.only(0, name::READ, Way::Silent);
    world.net.set(1, Way::Silent);
    let (waited, took) = world.wait(&[&ready, &silent, &nobody()], 0).await;
    assert_eq!(took, SECOND * 14, "4 s to find them, 5 s to look at them and 5 s for the recaps");
    assert_eq!(
        (ids(&waited, "ready"), ids(&waited, "away")),
        (vec![ready], vec![silent, nobody()])
    );
}

#[tokio::test(start_paused = true)]
async fn of_a_long_turn_on_a_slow_computer_a_wait_tells_the_end() {
    let world = World::new(&["Desk"]);
    let agent = world.start("Desk", "fail edit 450").await;
    world.later().await;
    world.net.set(0, Way::Late(2));
    let (waited, took) = world.wait(&[&agent], 45).await;
    assert_eq!(took, SECOND * 9, "the look at it, the look at all, and 5 s for its recap");
    let recap = &waited["ready"][0];
    assert_eq!((&recap["failed"], &recap["said"]), (&json!(true), &json!("edited 450 files")));
    // Of its 903 entries, 128 could be read in that time: 63 uses, the end of each, and more.
    assert_eq!((&recap["until"], &recap["older"]), (&json!(903), &json!(775)));
    let shown = recap["tools"].as_array().unwrap();
    assert_eq!(shown[0]["on"], "450.md");
    assert_eq!(shown.len() as u64 + recap["more_tools"].as_u64().unwrap(), 63);
}
