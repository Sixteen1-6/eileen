//! Each child's own Job Object on Windows (decision D86): made before the child, the child put
//! in it while still suspended, entered in the registry, and its completion port read by a
//! named thread that tells the [`Child`](super::Child) when the job is empty or reached its
//! memory limit. A sidecar is opted out of `EcoQoS` in the same moment.

use std::future::Future;
use std::io;
use std::os::windows::io::{AsHandle as _, OwnedHandle};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use process_wrap::tokio::ChildWrapper;
use tokio::sync::watch;

use super::{ChildClass, ChildSpec};
use crate::ffi::job::{self as sys, Job, JobMessage};
use crate::ipc::JobEntry;
use crate::qos::opt_child_out;

/// How often [`ChildJob::emptied`] counts the job's processes while no message has come.
const RECOUNT_EVERY: Duration = Duration::from_secs(1);

/// What the job's port has said so far.
#[derive(Debug, Default, Clone, Copy)]
struct State {
    /// No process is left in the job.
    empty: bool,
    /// The job reached its memory limit.
    memory_limit: bool,
}

/// A job made for a child that has not started yet.
#[derive(Debug)]
pub(super) struct Made {
    job: Job,
}

impl Made {
    /// The job `spec` asks for: kill-on-close, with its breakaway and memory limit.
    pub(super) fn new(spec: &ChildSpec) -> io::Result<Self> {
        Job::new(spec.breakaway_ok, spec.job_memory_limit_mb).map(|job| Self { job })
    }

    /// Puts `inner`, created suspended, in the job, enters the job in the registry, starts the
    /// port's reader and resumes the child. On an error the child is killed.
    pub(super) fn adopt(
        self,
        mut inner: Box<dyn ChildWrapper>,
        spec: &ChildSpec,
    ) -> io::Result<(Box<dyn ChildWrapper>, ChildJob)> {
        match self.adopt_child(inner.as_ref(), spec) {
            Ok(job) => Ok((inner, job)),
            Err(error) => {
                // Usually the job already took it with it; a child that never entered the job
                // is killed here.
                let _also = inner.start_kill();
                Err(error)
            }
        }
    }

    fn adopt_child(self, inner: &dyn ChildWrapper, spec: &ChildSpec) -> io::Result<ChildJob> {
        let missing = |what| io::Error::other(format!("the child started without {what}"));
        let process = inner.process_handle().ok_or_else(|| missing("a process handle"))?;
        self.job.assign(process)?;
        // What a session or a tool does may be slowed down.
        if spec.class == ChildClass::Sidecar {
            opt_child_out(spec.name, process);
        }
        let pid = inner.id().ok_or_else(|| missing("a process id"))?;
        let Job { job, port } = self.job;
        let job = Arc::new(job);
        let port = Arc::new(port);
        let entry = spec.jobs.as_ref().map(|jobs| jobs.enter(spec.job_key, Arc::clone(&job)));
        let (sender, state) = watch::channel(State::default());
        let reader = Arc::clone(&port);
        eileen_stdx::thread::spawn_named(format!("eileen-job-{}", spec.name), move || {
            read_port(&reader, &sender);
        })?;
        // From here an error drops the job: its registry entry goes, its reader stops and its
        // last handle closes, which kills the child.
        let child_job = ChildJob { _entry: entry, job, port, state };
        sys::resume_threads(pid)?;
        Ok(child_job)
    }
}

/// Reads the job's port until the job is empty or the [`ChildJob`] stops the reader.
fn read_port(port: &OwnedHandle, sender: &watch::Sender<State>) {
    loop {
        match sys::next_message(port.as_handle()) {
            Ok(JobMessage::Empty) => {
                sender.send_modify(|state| state.empty = true);
                return;
            }
            Ok(JobMessage::MemoryLimit) => sender.send_modify(|state| state.memory_limit = true),
            Ok(JobMessage::Other) => {}
            // A failed read ends the reader, and dropping the sender tells every waiter.
            Ok(JobMessage::Stop) | Err(_) => return,
        }
    }
}

/// A running child's job. Dropping it removes the registry entry, stops the port's reader and
/// closes this handle of the job, the last one once no caller check holds a copy, which kills
/// every process left in it.
#[derive(Debug)]
pub(super) struct ChildJob {
    _entry: Option<JobEntry>,
    job: Arc<OwnedHandle>,
    port: Arc<OwnedHandle>,
    state: watch::Receiver<State>,
}

impl ChildJob {
    /// Kills every process in the job.
    pub(super) fn kill(&self) -> io::Result<()> {
        sys::terminate(self.job.as_handle())
    }

    /// Waits until no process is left in the job, or its reader has ended. The OS does not
    /// guarantee the job's message that it is empty, so this also counts the job's processes
    /// itself, now and every [`RECOUNT_EVERY`] while it waits.
    pub(super) async fn emptied(&self) {
        let mut state = self.state.clone();
        loop {
            if matches!(sys::active_processes(self.job.as_handle()), Ok(0)) {
                return;
            }
            let said = state.wait_for(|state| state.empty);
            if tokio::time::timeout(RECOUNT_EVERY, said).await.is_ok() {
                return;
            }
        }
    }

    /// Resolves once the job reaches its memory limit; never if its reader ends first, or if
    /// the OS drops the message, which it does not guarantee.
    pub(super) fn memory_limit_hit(&self) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        let mut state = self.state.clone();
        Box::pin(async move {
            if state.wait_for(|state| state.memory_limit).await.is_err() {
                std::future::pending::<()>().await;
            }
        })
    }
}

impl Drop for ChildJob {
    fn drop(&mut self) {
        // The reader may have ended already, when the job emptied; the packet then waits in
        // the port until it closes.
        let _stopped = sys::stop_reader(self.port.as_handle());
    }
}
