//! The conformance suite of `MeshBackend` on each way there is to an agent.

use std::sync::Arc;

use eileen_contracts::ids::WallTime;
use eileen_mesh::backend::{
    Carried, Carry, Happened, Machine, MeshError, MeshEvent, Pending, Reach,
};
use eileen_mesh::host::Host;
use eileen_mesh::node::{Body, MachineId};
use eileen_rt::task::spawn;
use eileen_stdx::clock::ManualClock;
use tokio::sync::broadcast::{self, Receiver, Sender};

use self::suite::{Bench, Player, every_case};

#[path = "../conformance/backend.rs"]
mod suite;

/// A host in this process, with nothing between: what every other way is measured against.
struct Beside {
    machine: MachineId,
    host: Host,
    events: Sender<MeshEvent>,
}

impl Beside {
    fn new(machine: MachineId) -> Self {
        let host = Host::new(Box::new(Player), Arc::new(ManualClock::new(WallTime(5))));
        let (events, _) = broadcast::channel(1024);
        let (mut news, tell, from) = (host.news(), events.clone(), machine.clone());
        spawn("test.news", async move {
            while let Ok(news) = news.recv().await {
                let _unheard =
                    tell.send(MeshEvent { machine: from.clone(), what: Happened::News(news) });
            }
        });
        Self { machine, host, events }
    }
}

impl Carry for Beside {
    fn machines(&self) -> Pending<'_, Vec<Machine>> {
        let reach = Reach::Up { since: WallTime(5), release: "0.1.0".to_owned() };
        let machine = Machine { id: Some(self.machine.clone()), label: "beside".to_owned(), reach };
        Box::pin(async { Ok(vec![machine]) })
    }

    fn carry<'a>(&'a self, machine: &'a MachineId, name: &'a str, with: Body) -> Pending<'a, Body> {
        Box::pin(async move {
            if *machine != self.machine {
                return Err(MeshError::NoMachine);
            }
            Ok(self.host.ask(name, with)?)
        })
    }

    fn events(&self) -> Receiver<MeshEvent> {
        self.events.subscribe()
    }
}

#[tokio::test(start_paused = true)]
async fn a_host_in_this_process_conforms() {
    let machine = MachineId::from_random([1; 16]);
    let backend = Carried(Beside::new(machine.clone()));
    every_case(&Bench { backend: &backend, machine }).await;
}
