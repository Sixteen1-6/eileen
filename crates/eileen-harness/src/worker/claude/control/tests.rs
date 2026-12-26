//! What the driver makes of the CLI's answers about its mode, in whatever order they come.

use eileen_contracts::harness::WorkerRefusal;
use eileen_contracts::ids::Untrusted;
use tokio::time::Instant;

use super::Modes;
use crate::stream::control::{Mode, Requests};

/// Every order of one to three answers, by the places of their requests.
const ORDERS: [&[usize]; 9] = [
    &[0],
    &[0, 1],
    &[1, 0],
    &[0, 1, 2],
    &[0, 2, 1],
    &[1, 0, 2],
    &[1, 2, 0],
    &[2, 0, 1],
    &[2, 1, 0],
];

/// The mode a request asks for, and whether the CLI carries it out or refuses it.
const REQUESTS: [(Mode, bool); 4] =
    [(Mode::Bypass, true), (Mode::Bypass, false), (Mode::DontAsk, true), (Mode::DontAsk, false)];

/// What the driver tells of a session that is in `start` and is then asked for each of `asked`,
/// when the answers come in `order`.
fn told(start: Mode, asked: &[(Mode, bool)], order: &[usize]) -> Vec<Result<bool, WorkerRefusal>> {
    let mut modes = Modes { may_bypass: true, known: start, wanted: start };
    let mut requests = Requests::default();
    for (mode, _) in asked {
        modes.wanted = *mode;
        requests.set_mode(*mode, Instant::now()).unwrap();
    }
    let mut told = Vec::new();
    for place in order {
        let (mode, error) = match asked[*place] {
            (mode, true) => (Some(mode), None),
            (_, false) => (None, Some(Untrusted::new("not that mode".to_owned()))),
        };
        let Ok(reply) = requests.settle(&format!("eileen_{}", place + 1), mode, error) else {
            continue;
        };
        match modes.answered(&reply, &requests) {
            Ok(None) => {}
            Ok(Some(on)) => told.push(Ok(on)),
            // The session is ended, and no later answer is read.
            Err(refusal) => {
                told.push(Err(refusal));
                break;
            }
        }
    }
    told
}

#[test]
fn whatever_the_order_of_the_answers_the_caller_hears_once_where_the_session_is() {
    let mut cases = 0;
    for start in [Mode::DontAsk, Mode::Bypass] {
        for order in ORDERS {
            let mut lists = vec![Vec::new()];
            for _ in order {
                let longer =
                    |list: Vec<_>| REQUESTS.map(|next| [list.as_slice(), &[next]].concat());
                lists = lists.into_iter().flat_map(longer).collect();
            }
            for asked in lists {
                // The CLI takes them in the order they were written.
                let done = asked.iter().rev().find(|(_, done)| *done);
                let now = done.map_or(start, |(mode, _)| *mode);
                let (last, _) = asked[asked.len() - 1];
                let right = match (now, last) {
                    (Mode::Bypass, Mode::DontAsk) => Err(WorkerRefusal::PermissionMode),
                    (Mode::Bypass, Mode::Bypass) => Ok(true),
                    (Mode::DontAsk, Mode::Bypass | Mode::DontAsk) => Ok(false),
                };
                let what = format!("from {start:?}, asked {asked:?}, answered in {order:?}");
                assert_eq!(told(start, &asked, order), [right], "{what}");
                cases += 1;
            }
        }
    }
    assert_eq!(cases, 2 * (4 + 2 * 16 + 6 * 64), "each once");
}
