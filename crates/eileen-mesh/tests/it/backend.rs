//! The conformance suite of `MeshBackend` on each way there is to an agent.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use eileen_contracts::ids::{Untrusted, WallTime};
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
#[derive(Clone)]
struct Beside {
    machine: MachineId,
    host: Host,
    events: Sender<MeshEvent>,
    away: Arc<AtomicBool>,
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
        Self { machine, host, events, away: Arc::default() }
    }

    fn reach(&self, there: bool) {
        self.away.store(!there, Ordering::Relaxed);
        let what = if there { Happened::Up } else { Happened::Away };
        let _unheard = self.events.send(MeshEvent { machine: self.machine.clone(), what });
    }
}

impl Carry for Beside {
    fn machines(&self) -> Pending<'_, Vec<Machine>> {
        let reach = if self.away.load(Ordering::Relaxed) {
            Reach::Away { since: None, why: None }
        } else {
            Reach::Up { since: WallTime(5), release: Untrusted::new("0.1.0".to_owned()) }
        };
        let machine = Machine { id: Some(self.machine.clone()), label: "beside".to_owned(), reach };
        Box::pin(async { Ok(vec![machine]) })
    }

    fn carry<'a>(&'a self, machine: &'a MachineId, name: &'a str, with: Body) -> Pending<'a, Body> {
        Box::pin(async move {
            if *machine != self.machine {
                return Err(MeshError::NoMachine);
            }
            if self.away.load(Ordering::Relaxed) {
                return Err(MeshError::Away("asleep".to_owned()));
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
    let beside = Beside::new(machine.clone());
    let backend = Carried(beside.clone());
    let reach = move |there| beside.reach(there);
    every_case(&Bench { backend: &backend, machine, reach: Some(&reach) }).await;
}
