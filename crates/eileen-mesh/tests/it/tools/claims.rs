//! An agent that a second computer says it has, too.

use super::trouble::claim;
use super::*;

/// What each computer's entry in a list says: its agents, and why something is amiss.
async fn listed(world: &World, args: Value) -> Vec<(Vec<Value>, Value)> {
    let list = world.call("mesh_list", args).await.unwrap();
    let machines = list["machines"].as_array().unwrap().iter();
    let shown = machines.map(|one| {
        let agents = one["agents"].as_array().unwrap().iter();
        (agents.map(|agent| agent["agent"].clone()).collect(), one["why"].clone())
    });
    shown.collect()
}

#[tokio::test(start_paused = true)]
async fn a_list_leaves_out_what_a_computer_claims_of_another_ones_and_says_so() {
    let world = World::new(&["Desk", "Laptop"]);
    let agent = world.start("Desk", "one").await;
    let own = world.start("Laptop", "one").await;
    claim(&world, &agent).await;
    let claims = json!("it also says that it has agents of another computer, left out here: 1");
    let desk = (vec![agent], json!(null));
    let laptop = (vec![own], claims);
    assert_eq!(listed(&world, json!({})).await, [desk, laptop.clone()]);
    let alone = listed(&world, json!({"machine": "Laptop"})).await;
    assert_eq!(alone, std::slice::from_ref(&laptop));
    world.net.set(0, Way::Away);
    let away = (vec![], json!("asleep"));
    assert_eq!(listed(&world, json!({})).await, [away, laptop], "nor while its own one is away");
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_a_list_showed_on_one_computer_is_not_taken_over_by_another() {
    let world = World::new(&["Desk", "Laptop"]);
    let agent = world.start("Desk", "one").await;
    // Another Eileen, which started nothing.
    let after = world.another();
    assert_eq!(after.count().await, [1, 0]);
    claim(&after, &agent).await;
    after.net.set(0, Way::Away);
    let tell =
        async |text: &str| after.call("mesh_tell", json!({"agent": agent, "text": text})).await;
    let words = tell("while it is away").await.unwrap_err();
    assert!(words.starts_with("\"Desk\" cannot be reached now"), "{words}");
    after.net.set(0, Way::There);
    assert_eq!(tell("once it is back").await.unwrap()["machine"], "Desk");
    assert_eq!(after.net.asked(1, name::TELL).len(), 0, "Laptop heard nothing of it");
}

#[tokio::test(start_paused = true)]
async fn an_agent_is_not_held_to_a_computer_while_another_could_not_be_asked() {
    for way in [Way::Away, Way::Silent, Way::Busy, Way::Garbled] {
        let world = World::new(&["Desk", "Laptop", "new Tablet"]);
        let agent = world.start("Desk", "one").await;
        claim(&world, &agent).await;
        // Another Eileen, which started nothing, and can ask only the one that says what is not so.
        let after = world.another();
        after.net.set(0, way);
        after.count().await;
        let tell = json!({"agent": agent, "text": "two"});
        let told = after.call("mesh_tell", tell.clone()).await.unwrap();
        assert_eq!(told["machine"], "Laptop", "for this call, nobody else has it");
        after.net.set(0, Way::There);
        let both = format!(
            "Two computers say that they have the agent {}, \"Desk\" and \"Laptop\", so nothing was \
             asked of either. Tell the person: one of them says what is not so.",
            agent.as_str().unwrap()
        );
        let wait = json!({"agents": [agent]});
        for (tool, args) in [("mesh_tell", tell), ("mesh_wait", wait)] {
            let words = after.call(tool, args).await.unwrap_err();
            assert_eq!(words, both, "{tool} {way:?}");
        }
        assert_eq!(after.count().await, [1, 1, 0], "nobody can say here which of the two it is");
    }
}

#[tokio::test(start_paused = true)]
async fn an_agent_is_where_it_was_started_though_no_answer_came() {
    let world = World::new(&["Desk", "Laptop"]);
    world.net.set(0, Way::Mute);
    let start = json!({"machine": "Desk", "route": "claude", "name": "player", "task": "one"});
    world.call("mesh_start", start).await.unwrap_err();
    world.net.set(0, Way::There);
    world.net.set(1, Way::Silent);
    let desk = listed(&world, json!({"machine": "Desk"})).await;
    let asked = Instant::now();
    let tell = json!({"agent": desk[0].0[0], "text": "two"});
    world.call("mesh_tell", tell).await.unwrap();
    assert_eq!(asked.elapsed(), Duration::ZERO, "Laptop is not asked whether it has it too");
}

#[tokio::test(start_paused = true)]
async fn a_list_of_one_computer_holds_no_agent_to_it() {
    let world = World::new(&["Desk", "Laptop"]);
    let agent = world.start("Desk", "one").await;
    claim(&world, &agent).await;
    let after = world.another();
    let laptop = (vec![agent.clone()], json!(null));
    assert_eq!(listed(&after, json!({"machine": "Laptop"})).await, [laptop], "as far as is known");
    let tell = json!({"agent": agent, "text": "two"});
    let words = after.call("mesh_tell", tell).await.unwrap_err();
    assert!(words.starts_with("Two computers say that they have the agent"), "{words}");
}

#[tokio::test(start_paused = true)]
async fn an_interrupt_that_one_computer_lost_is_a_new_one_to_another() {
    let world = World::new(&["Desk", "Laptop"]);
    let agent = world.start("Desk", "work").await;
    claim(&world, &agent).await;
    let after = world.another();
    let one = json!({"agent": agent});
    // Laptop says that it has the agent, and then nothing more.
    after.net.set(0, Way::Away);
    after.net.set(1, Way::Late(2));
    let falls_silent = async {
        sleep(SECOND).await;
        after.net.set(1, Way::Mute);
    };
    let (lost, ()) = tokio::join!(after.call("mesh_interrupt", one.clone()), falls_silent);
    let words = lost.unwrap_err();
    assert!(words.starts_with("\"Laptop\" gave no answer in time."), "{words}");
    after.net.set(0, Way::There);
    after.net.set(1, Way::Forgotten);
    after.call("mesh_interrupt", one).await.unwrap();
    let [desk, laptop] = [0, 1].map(|one| after.net.asked(one, name::INTERRUPT));
    assert_ne!(desk[0]["input"], laptop[0]["input"], "Desk hears it for the first time");
}
