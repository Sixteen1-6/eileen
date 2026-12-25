//! What `mesh_recap` says to a caller that knows a part already.

use super::*;

/// The recap of what came after a recap.
async fn after(world: &World, recap: &Value) -> Value {
    let args = json!({"agent": recap["agent"]["agent"], "after": recap["until"]});
    world.call("mesh_recap", args).await.unwrap()
}

#[tokio::test(start_paused = true)]
async fn a_tool_that_fails_after_a_recap_is_told_by_the_next_one() {
    let world = World::new(&["Desk"]);
    let agent = world.start("Desk", "break 20").await;
    world.later().await;
    let recap = world.call("mesh_recap", json!({"agent": agent})).await.unwrap();
    let uses = |failed| json!([{"tool": "Bash", "on": "cargo test", "times": 1, "failed": failed}]);
    assert_eq!((&recap["agent"]["state"], &recap["tools"]), (&json!("working"), &uses(0)));
    world.wait(&[&agent], 45).await;
    let next = after(&world, &recap).await;
    assert_eq!((&next["said"], &next["tools"]), (&json!("broke it"), &uses(1)));
}

#[tokio::test(start_paused = true)]
async fn with_nothing_new_it_still_says_how_the_agent_ended() {
    let world = World::new(&["Desk"]);
    for (task, failed, said, ended) in [
        ("one", false, None, None),
        ("fail", true, Some("did fail"), None),
        ("leave", false, None, Some("exited")),
    ] {
        let agent = world.start("Desk", task).await;
        let (waited, _) = world.wait(&[&agent], 45).await;
        let recap = &waited["ready"][0];
        let nothing = after(&world, recap).await;
        assert_eq!((&nothing["until"], &nothing["older"]), (&recap["until"], &json!(0)));
        assert_eq!((&nothing["failed"], &nothing["said"]), (&json!(failed), &json!(said)));
        assert_eq!(nothing["ended"], json!(ended), "{task}");
    }
}
