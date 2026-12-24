//! Connections that stand still for a while, and those that are cut with answers on their way.

use std::pin::pin;

use eileen_contracts::mesh::AgentEntry;

use super::*;
use crate::host::tests::interrupt;

const SECOND: Duration = Duration::from_secs(1);

type Ends = (Conn<DuplexStream>, Conn<DuplexStream>);

fn remote() -> Remote {
    Remote::new(MachineId::from_random([2; 16]), broadcast::channel(1).0)
}

/// Runs both ends of a connection until `until` is over. Then it is cut.
async fn during<T>(
    (mut home, mut here): Ends,
    (remote, host): (&Remote, &Host),
    until: impl Future<Output = T>,
) -> T {
    let done = tokio::select! {
        end = talk(&mut home, None, Some(remote)) => panic!("{end}"),
        end = talk(&mut here, Some(host), None) => panic!("{end}"),
        done = until => done,
    };
    remote.away("it was cut");
    done
}

/// "Stop that, do this instead", of agent 1.
async fn stop_and_do_this_instead(remote: &Remote) {
    let (stops, tells) = tokio::join!(
        remote.carry(name::INTERRUPT, interrupt(1, 1)),
        remote.carry(name::TELL, tell(1, 1, "do this instead")),
    );
    assert!(stops.is_ok() && tells.is_ok(), "{stops:?} {tells:?}");
    settle().await;
}

/// How many turns of agent 1 have ended, and what it does now.
fn turns(host: &Host) -> (usize, AgentState) {
    let page = page(host, 1);
    let ends = |entry: &&AgentEntry| matches!(entry.event, AgentEvent::TurnEnded { .. });
    (page.entries.iter().filter(ends).count(), page.agent.state)
}

#[tokio::test(start_paused = true)]
async fn an_interrupt_made_again_after_a_pause_ends_nothing_that_was_given_after_it() {
    let (remote, host) = (remote(), host());
    host.ask(name::START, start(1, "work")).unwrap();
    let (mut home, mut here) = linked(1 << 16).await;
    let pauses = async {
        let mut talks = pin!(talk(&mut here, Some(&host), None));
        tokio::select! {
            end = &mut talks => panic!("{end}"),
            () = sleep(SECOND) => {}
        }
        // Longer than an answer may take, and too short to be given up for.
        sleep(22 * SECOND).await;
        talks.await
    };
    let orders = async {
        sleep(2 * SECOND).await;
        let asked = Instant::now();
        stop_and_do_this_instead(&remote).await;
        assert!(asked.elapsed() > 20 * SECOND, "both were asked twice: {:?}", asked.elapsed());
    };
    tokio::select! {
        end = talk(&mut home, None, Some(&remote)) => panic!("{end}"),
        end = pauses => panic!("{end}"),
        () = orders => {}
    }
    assert_eq!(turns(&host), (1, AgentState::Working), "it does what it was told instead");
}

#[tokio::test(start_paused = true)]
async fn an_interrupt_made_again_after_a_cut_ends_nothing_that_was_given_after_it() {
    let (remote, host) = (remote(), host());
    host.ask(name::START, start(1, "work")).unwrap();
    settle().await;
    let both_done = async {
        // Its task, its start, the end of the turn, and the message.
        while page(&host, 1).agent.last < 4 {
            settle().await;
        }
        assert_eq!(turns(&host), (1, AgentState::Working));
    };
    let network = async {
        // It carries so little that both answers are still on their way.
        during(linked_over(slow(4096)).await, (&remote, &host), both_done).await;
        during(linked(1 << 16).await, (&remote, &host), pending::<End>()).await
    };
    tokio::select! {
        end = network => panic!("{end}"),
        () = stop_and_do_this_instead(&remote) => {}
    }
    assert_eq!(turns(&host), (1, AgentState::Working), "it does what it was told instead");
}
