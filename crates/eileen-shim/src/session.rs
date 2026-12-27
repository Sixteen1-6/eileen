//! One claude CLI session: its lines, the pipe and the time, each told to the [`Bridge`].

use std::time::Duration;

use eileen_contracts::core_io::Content;
use eileen_contracts::ids::{MonoTime, Untrusted};
use eileen_contracts::tools::{ResultLine, ShimLine};
use eileen_mcp::bridge::{Bridge, Out};
use eileen_rt::channel::{Receiver, Sender};
use tokio::time::{Instant, sleep_until, timeout};

use crate::pipe::{Event, Pipe};

/// Serves the session until `lines` ends, which is the CLI closing the shim's stdin, or until
/// nobody takes `replies`: at once when their reader is gone, and after [`REPLY_WITHIN`] when it
/// is stuck, since a wait for it is a wait in which nothing else is seen, the end of `lines`
/// included.
///
/// Everything happens in this one task, so the bridge and the pipe always agree on whether
/// there is a pipe. It stops taking lines while the pipe has no room, and waits for the CLI to
/// take a reply before it reads another from the pipe, so neither side can fill this process.
pub(crate) async fn run(
    mut bridge: Bridge,
    mut pipe: Pipe,
    mut lines: Receiver<String>,
    replies: Sender<String>,
) {
    let start = Instant::now();
    let now = || MonoTime(u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX));
    let mut out = Vec::new();
    loop {
        let deadline = bridge.deadline();
        let due = start + Duration::from_nanos(deadline.unwrap_or_default().0);
        tokio::select! {
            event = pipe.next() => match event {
                Event::Welcomed(welcome) => bridge.welcomed(now(), welcome, &mut out),
                Event::Answered(result) => bridge.answered(now(), result, &mut out),
                Event::Lost => bridge.lost(&mut out),
                Event::Absent => bridge.absent(now(), &mut out),
            },
            line = lines.recv(), if pipe.has_room() => match line {
                Some(line) => bridge.client(now(), &line, &mut out),
                None => return,
            },
            () = sleep_until(due), if deadline.is_some() => bridge.expire(now(), &mut out),
        }
        for line in send(now(), &mut bridge, &mut pipe, &mut out) {
            match timeout(REPLY_WITHIN, replies.send(line)).await {
                Ok(Ok(())) => {}
                Ok(Err(_)) => return,
                Err(_) => {
                    tracing::warn!("the client stopped reading and the session ends");
                    return;
                }
            }
        }
    }
}

/// Queues the dispatcher's lines on the pipe and gives back the client's. A call too large for
/// the pipe is answered here, which can make room for one that waited.
fn send(now: MonoTime, bridge: &mut Bridge, pipe: &mut Pipe, out: &mut Vec<Out>) -> Vec<String> {
    let mut to_client = Vec::new();
    while !out.is_empty() {
        let mut unsent = Vec::new();
        for line in out.drain(..) {
            match line {
                Out::Client(line) => to_client.push(line),
                Out::Dispatcher(line) => {
                    if pipe.send(&line).is_err()
                        && let ShimLine::Call(call) = line
                    {
                        unsent.push(call.id);
                    }
                }
            }
        }
        for id in unsent {
            let content = vec![Content::Text(Untrusted::new(TOO_LARGE.to_owned()))];
            bridge.answered(now, ResultLine { id, content, is_error: true }, out);
        }
    }
    to_client
}

/// How long the CLI may leave no room for one more reply.
const REPLY_WITHIN: Duration = Duration::from_secs(30);

const TOO_LARGE: &str = "This call's arguments are too large to send, so it was not made.";

#[cfg(test)]
mod tests;
