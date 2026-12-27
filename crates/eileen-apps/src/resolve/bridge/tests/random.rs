//! A bridge that is started, stopped and stuck while requests come and are cancelled, all in a
//! random order.

use std::collections::BTreeMap;

use eileen_contracts::ids::MonoTime;
use proptest::prelude::*;
use serde_json::json;

use super::{READY, SECOND};
use crate::resolve::bridge::methods::{Hello, LoadProject, Method, Timelines};
use crate::resolve::bridge::{
    Answer, Bridge, Failure, MAX_WAITING, Noise, NotTaken, RequestId, START_NS, STUCK_NS, Step,
};

/// What can happen around a bridge.
#[derive(Debug, Clone)]
enum Event {
    Pass(u64),
    /// A bridge process is started, also where one runs already, or the one there is ends.
    Start,
    End,
    /// The bridge says that it is ready.
    Ready,
    /// Another request comes, of one of three methods, which can wait this long.
    Send(u8, u64),
    /// One of the requests so far is cancelled.
    Cancel(prop::sample::Index),
    /// The bridge answers the request that it has.
    Answer(bool),
    /// It prints something, or answers a request that it does not have.
    Noise(prop::sample::Index),
}

fn events() -> impl Strategy<Value = Vec<Event>> {
    let which = any::<prop::sample::Index>;
    let event = prop_oneof![
        4 => (0..15 * SECOND).prop_map(Event::Pass),
        1 => (0..100 * SECOND).prop_map(Event::Pass),
        2 => Just(Event::Start),
        1 => Just(Event::End),
        4 => Just(Event::Ready),
        6 => (0..3_u8, 0..120 * SECOND).prop_map(|(method, wait)| Event::Send(method, wait)),
        2 => which().prop_map(Event::Cancel),
        5 => any::<bool>().prop_map(Event::Answer),
        1 => which().prop_map(Event::Noise),
    ];
    prop::collection::vec(event, 0..120)
}

/// A request that was taken.
struct Request {
    send_before: u64,
    time_ns: u64,
    /// When it was written to the bridge.
    written: Option<u64>,
    /// How it ended, and whether a late answer came after that.
    ended: Option<Result<(), Failure>>,
    late: bool,
}

/// What is true, whatever [`Bridge`] makes of it.
#[derive(Default)]
struct World {
    bridge: Bridge,
    now: u64,
    /// When the bridge process was started, if one runs, and whether it said that it is ready.
    started: Option<u64>,
    ready: bool,
    /// Whether it was to be stopped.
    stop: bool,
    requests: BTreeMap<RequestId, Request>,
    /// The request that the bridge process has.
    has: Option<RequestId>,
}

impl World {
    fn happen(&mut self, event: &Event) {
        match *event {
            Event::Pass(ns) => self.now += ns,
            Event::Start => {
                let answer = self.bridge.started(MonoTime(self.now));
                self.end(answer);
                self.started = Some(self.now);
            }
            Event::End if self.started.is_some() => {
                let answer = self.bridge.stopped();
                self.end(answer);
            }
            Event::Ready if self.started.is_some() => {
                self.ready |= !self.stop;
                assert_eq!(self.bridge.on_line(READY), Ok(None));
            }
            Event::Send(method, wait) => {
                let load = LoadProject { name: "Holiday".to_owned() };
                match method {
                    0 => self.send(&Timelines, wait),
                    1 => self.send(&load, wait),
                    _ => self.send(&Hello, wait),
                }
            }
            Event::Cancel(which) if !self.requests.is_empty() => {
                let ids: Vec<_> = self.requests.keys().copied().collect();
                let id = *which.get(&ids);
                let running = self.requests[&id].ended.is_none();
                let answer = self.bridge.cancel(id);
                assert_eq!(answer.as_ref().map(|answer| answer.id), running.then_some(id));
                self.take(answer);
            }
            Event::Answer(good) if let Some(id) = self.has => {
                let error = json!({ "code": "refused", "message": "no" });
                let line = if good {
                    json!({ "id": id.0, "result": {} })
                } else {
                    json!({ "id": id.0, "error": error })
                };
                let answer = self.bridge.on_line(line.to_string().as_bytes()).unwrap().unwrap();
                assert_eq!((answer.id, answer.outcome.is_ok()), (id, good));
                self.take(Some(answer));
            }
            Event::Noise(which) => {
                let other = which.index(100) as u64;
                let line = json!({ "id": other, "result": {} }).to_string();
                if self.has != Some(RequestId(other)) {
                    let noise = Err(Noise::NotAsked(other));
                    assert_eq!(self.bridge.on_line(line.as_bytes()), noise);
                }
            }
            Event::End | Event::Ready | Event::Cancel(_) | Event::Answer(_) => {}
        }
        self.steps();
    }

    fn send<M: Method>(&mut self, request: &M, wait: u64) {
        let send_before = self.now + wait;
        let waits = |request: &&Request| request.ended.is_none() && request.written.is_none();
        let full = self.requests.values().filter(waits).count() == MAX_WAITING;
        match self.bridge.send(request, MonoTime(send_before)) {
            Err(refused) => assert_eq!((refused, full), (NotTaken::Busy, true)),
            Ok(id) => {
                assert!(!full);
                let last = self.requests.last_key_value().map(|(last, _)| *last);
                assert!(last < Some(id), "a number was used twice");
                let request = Request {
                    send_before,
                    time_ns: M::TIME_NS,
                    written: None,
                    ended: None,
                    late: false,
                };
                self.requests.insert(id, request);
            }
        }
    }

    /// The bridge process that ran, if one did, is gone, and with it the request that it had.
    fn end(&mut self, answer: Option<Answer>) {
        assert_eq!(answer.as_ref().map(|answer| answer.id), self.has);
        self.take(answer);
        (self.started, self.ready, self.stop) = (None, false, false);
    }

    /// The end of a request, or what came of it later. Each comes once.
    fn take(&mut self, answer: Option<Answer>) {
        let Some(Answer { id, late, outcome }) = answer else { return };
        let request = self.requests.get_mut(&id).unwrap();
        if outcome == Err(Failure::NotSent) {
            assert_eq!(request.written, None, "it was sent");
        } else {
            assert_eq!(self.has, Some(id), "the bridge does not have it");
        }
        let early =
            |outcome: &Result<_, _>| matches!(outcome, Err(Failure::TimedOut | Failure::Cancelled));
        let outcome = outcome.map(drop);
        if late {
            assert!(request.ended.as_ref().is_some_and(early) && !request.late);
            assert!(!early(&outcome));
            request.late = true;
        } else {
            assert_eq!(request.ended, None, "it ended twice");
            request.ended = Some(outcome.clone());
        }
        if !early(&outcome) && outcome != Err(Failure::NotSent) {
            self.has = None;
        }
    }

    /// Does what [`Bridge::step`] says, until it says to wait.
    fn steps(&mut self) -> Option<u64> {
        loop {
            match self.bridge.step(MonoTime(self.now)) {
                Step::Write(line) => self.write(&line),
                Step::Ended(answer) => {
                    let request = &self.requests[&answer.id];
                    let due = match request.written {
                        Some(at) => at + request.time_ns,
                        None => request.send_before,
                    };
                    assert!(due <= self.now, "its time was not up");
                    self.take(Some(answer));
                }
                Step::Stop => {
                    assert!(!self.stop, "it is told once");
                    let since = match self.has {
                        Some(id) => {
                            let request = &self.requests[&id];
                            assert!(request.ended.is_some());
                            request.written.unwrap() + request.time_ns + STUCK_NS
                        }
                        None => self.started.unwrap() + START_NS,
                    };
                    assert!(since <= self.now && self.has.is_some() == self.ready);
                    self.stop = true;
                }
                Step::Wait(at) => return self.wait(at.map(|at| at.0)),
            }
        }
    }

    fn write(&mut self, line: &str) {
        assert!(self.ready && !self.stop, "nobody listens");
        assert_eq!(self.has, None, "one at a time");
        let (id, rest) = line.split_once('\t').unwrap();
        assert!(rest.ends_with('\n') && rest.matches('\n').count() == 1);
        let id = RequestId(id.parse().unwrap());
        let waiting = |request: &Request| request.ended.is_none() && request.written.is_none();
        let first = self.requests.iter().find(|(_, request)| waiting(request)).unwrap();
        assert_eq!(*first.0, id, "the first to come is the first to go");
        let request = self.requests.get_mut(&id).unwrap();
        assert!(self.now < request.send_before);
        request.written = Some(self.now);
        self.has = Some(id);
    }

    /// Nothing is due now, and nothing that comes due is slept through.
    fn wait(&self, at: Option<u64>) -> Option<u64> {
        assert!(at.is_none_or(|at| at > self.now));
        let mut waiting = false;
        for request in self.requests.values().filter(|request| request.ended.is_none()) {
            let due = match request.written {
                Some(since) => since + request.time_ns,
                None => request.send_before,
            };
            assert!(at.is_some_and(|at| at <= due), "its time would pass");
            waiting |= request.written.is_none();
        }
        let free = self.ready && !self.stop && self.has.is_none();
        assert!(!(free && waiting), "a request waits although the bridge is free");
        if let Some(since) = self.started.filter(|_| !self.stop) {
            if !self.ready {
                assert!(at.is_some_and(|at| at <= since + START_NS), "it may never be ready");
            } else if let Some(id) = self.has {
                let request = &self.requests[&id];
                let stuck = request.written.unwrap() + request.time_ns + STUCK_NS;
                assert!(at.is_some_and(|at| at <= stuck), "it may be stuck");
            }
        }
        at
    }
}

proptest! {
    #[test]
    fn every_request_ends_once_and_only_one_is_on_its_way(events in events()) {
        let mut world = World::default();
        for event in &events {
            world.happen(event);
        }
        // From here on nothing comes from the bridge, and the sidecar only waits as it is told.
        let mut left = 1_000;
        while let Some(at) = world.steps() {
            world.now = at;
            left -= 1;
            prop_assert!(left > 0, "it never rests");
        }
        prop_assert!(world.requests.values().all(|request| request.ended.is_some()));
        if world.started.is_some() {
            prop_assert!(world.stop || world.ready && world.has.is_none(), "it is stuck");
            let answer = world.bridge.stopped();
            world.end(answer);
        }
        prop_assert_eq!(world.has, None);
        prop_assert_eq!(world.steps(), None);
    }
}
