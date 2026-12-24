//! The `mesh_link` target's oracle. Its first byte picks what the rest is:
//!
//! - 0: what a stranger sends to a listener, from its hello on.
//! - 1: what a stranger answers to a dialer.
//! - Any other: steps on a link (even) or a pairing (odd) between two honest ends, with
//!   somebody on the path who changes and drops bytes. Two bytes each: what to do, and a value.
//!   The bit 0x10 gives a sign of life first.

use std::time::Duration;

use crate::link::{
    Desk, Event, Fresh, Hello, Line, LinkError, MachineKeys, PairingCode, PublicKey,
};

type Broken = &'static str;

const NOW: Duration = Duration::from_secs(1);
/// The most steps one input takes, each of which may encrypt a message.
const MAX_STEPS: usize = 256;

pub(super) fn holds(data: &[u8]) -> Result<(), Broken> {
    let Some((mode, rest)) = data.split_first() else { return Ok(()) };
    let dialer = MachineKeys::from_secret([1; 32]).map_err(|_| "a secret key was refused")?;
    let listener = MachineKeys::from_secret([2; 32]).map_err(|_| "a secret key was refused")?;
    match mode {
        0 => to_listener(rest, &dialer, &listener),
        1 => {
            stranger(rest, || {
                Ok(Line::dial_pairing(&dialer, code(), None, Fresh::new([3; 33]), NOW).0)
            })?;
            stranger(rest, || {
                Ok(Line::dial_link(&dialer, listener.public(), Fresh::new([3; 33]), NOW).0)
            })
        }
        _ => Path::new(mode % 2 == 1, &dialer, &listener)?.walk(rest),
    }
}

fn code() -> PairingCode {
    PairingCode::from_random([5; 20])
}

/// What `listener` makes of a stranger's bytes, their hello included.
fn to_listener(bytes: &[u8], dialer: &MachineKeys, listener: &MachineKeys) -> Result<(), Broken> {
    let Ok(Some((hello, read))) = Hello::read(bytes) else { return Ok(()) };
    let rest = bytes.get(read..).ok_or("a hello is longer than what was received")?;
    stranger(rest, || accept(&hello, listener, dialer.public()))
}

/// The listener that answers `hello`, whichever of the two it asks for.
fn accept(hello: &Hello, keys: &MachineKeys, peer: PublicKey) -> Result<Line, LinkError> {
    let fresh = || Fresh::new([4; 33]);
    let linked = Line::accept_link(keys, hello, &[peer], fresh(), NOW);
    let mut desk = Desk::default();
    desk.open(code(), None, NOW);
    match desk.offer(NOW) {
        Some(offer) if linked.is_err() => Line::accept_pairing(keys, hello, &offer, fresh(), NOW),
        _ => linked,
    }
}

/// Someone with neither the code nor a pinned key learns and causes nothing, and it makes no
/// difference in what pieces their bytes arrive.
fn stranger(bytes: &[u8], line: impl Fn() -> Result<Line, LinkError>) -> Result<(), Broken> {
    let (Ok(mut whole), Ok(mut pieces)) = (line(), line()) else { return Ok(()) };
    let (mut whole_out, mut pieces_out) = (Vec::new(), Vec::new());
    let at_once = whole.receive(bytes, NOW, &mut whole_out);
    if at_once.as_ref().is_ok_and(|events| !events.is_empty()) {
        return Err("a stranger's bytes became an event");
    }
    let mut one_by_one = Ok(Vec::new());
    for byte in bytes {
        one_by_one = pieces.receive(&[*byte], NOW, &mut pieces_out);
        match &one_by_one {
            Ok(events) if !events.is_empty() => return Err("a stranger's byte became an event"),
            Ok(_) => {}
            Err(_) => break,
        }
    }
    if at_once != one_by_one {
        return Err("the same bytes read two ways");
    }
    if at_once.is_ok() && whole_out != pieces_out {
        return Err("the same bytes got two answers");
    }
    if at_once.is_err() && !(whole.ended() && pieces.ended() && whole_out.is_empty()) {
        return Err("a line went on after an error");
    }
    Ok(())
}

/// One end, with what is under way to it and what it was sent.
struct End {
    line: Line,
    /// The key the other end really has.
    peer: PublicKey,
    incoming: Vec<u8>,
    /// Messages the other end sent that this one has not received.
    owed: std::collections::VecDeque<Vec<u8>>,
    approved: bool,
    /// How many signs of life it gave.
    signs: u64,
}

/// Two honest ends and the path between them.
struct Path {
    ends: [End; 2],
    pairing: bool,
    /// Whether the path changed or dropped anything.
    touched: bool,
}

impl Path {
    fn new(pairing: bool, dialer: &MachineKeys, listener: &MachineKeys) -> Result<Self, Broken> {
        let fresh = Fresh::new([3; 33]);
        let (dials, hello) = if pairing {
            Line::dial_pairing(dialer, code(), None, fresh, NOW)
        } else {
            Line::dial_link(dialer, listener.public(), fresh, NOW)
        };
        let Ok(Some((hello, _))) = Hello::read(&hello) else {
            return Err("a dialer's own hello does not read back");
        };
        let accepts = accept(&hello, listener, dialer.public())
            .map_err(|_| "a listener refused an honest hello")?;
        let end = |line, peer, incoming| End {
            line,
            peer,
            incoming,
            owed: std::collections::VecDeque::new(),
            approved: false,
            signs: 0,
        };
        Ok(Self {
            ends: [
                end(dials, listener.public(), hello.answer()),
                end(accepts, dialer.public(), Vec::new()),
            ],
            pairing,
            touched: false,
        })
    }

    fn walk(mut self, steps: &[u8]) -> Result<(), Broken> {
        for step in steps.as_chunks::<2>().0.iter().take(MAX_STEPS) {
            let [what, value] = *step;
            let dialer = what & 1 == 0;
            if what & 0x10 != 0 {
                self.sign(dialer)?;
            }
            match what >> 1 & 7 {
                0 | 1 => self.deliver(dialer, usize::from(value))?,
                2 | 3 => self.deliver(dialer, usize::MAX)?,
                4 => self.send(dialer, usize::from(value) * 97)?,
                5 => self.approve(dialer)?,
                6 => self.change(dialer, usize::from(value)),
                _ => self.lose(dialer, usize::from(value)),
            }
        }
        if !self.touched {
            self.settle()?;
        }
        Ok(())
    }

    /// The end that acts and the other one.
    const fn ends(&mut self, dialer: bool) -> (&mut End, &mut End) {
        let [dials, accepts] = &mut self.ends;
        if dialer { (dials, accepts) } else { (accepts, dials) }
    }

    fn deliver(&mut self, dialer: bool, most: usize) -> Result<(), Broken> {
        let (pairing, touched) = (self.pairing, self.touched);
        let (to, from) = self.ends(dialer);
        if to.line.ended() || to.incoming.is_empty() {
            return Ok(());
        }
        let bytes: Vec<u8> = to.incoming.drain(..most.min(to.incoming.len())).collect();
        let Ok(events) = to.line.receive(&bytes, NOW, &mut from.incoming) else {
            return if touched { Ok(()) } else { Err("honest bytes ended a line") };
        };
        if to.line.confirmed() > to.signs {
            return Err("a sign of life was confirmed that nobody gave");
        }
        for event in events {
            match event {
                Event::Found { machine, expected: false } if pairing && machine == to.peer => {}
                Event::Paired(machine) if pairing && machine == to.peer => {
                    if !(to.approved && from.approved) {
                        return Err("paired before both people approved");
                    }
                }
                Event::Up(machine) if !pairing && machine == to.peer => {}
                Event::Message(message) if !pairing => {
                    if to.owed.pop_front() != Some(message) {
                        return Err("a message was changed, repeated, skipped or made up");
                    }
                }
                Event::Found { .. }
                | Event::Paired(_)
                | Event::Up(_)
                | Event::Message(_)
                | Event::Closed => return Err("an event that nobody caused"),
            }
        }
        Ok(())
    }

    fn send(&mut self, dialer: bool, length: usize) -> Result<(), Broken> {
        let pairing = self.pairing;
        let (from, to) = self.ends(dialer);
        let count = u8::try_from(to.owed.len() % 251).unwrap_or_default();
        let message = vec![count; length];
        if from.line.send(&message, &mut to.incoming).is_ok() {
            if pairing {
                return Err("a pairing line sent a message");
            }
            to.owed.push_back(message);
        }
        Ok(())
    }

    fn sign(&mut self, dialer: bool) -> Result<(), Broken> {
        let pairing = self.pairing;
        let (from, to) = self.ends(dialer);
        if from.line.sign(&mut to.incoming).is_ok() {
            if pairing {
                return Err("a pairing line gave a sign of life");
            }
            from.signs += 1;
        }
        Ok(())
    }

    fn approve(&mut self, dialer: bool) -> Result<(), Broken> {
        let (end, other) = self.ends(dialer);
        match end.line.approve(&mut other.incoming) {
            Ok(_) if end.approved => Err("one person approved twice"),
            Ok(Some(event)) if !other.approved || event != Event::Paired(end.peer) => {
                Err("an approval paired by itself or with someone else")
            }
            Ok(_) => {
                end.approved = true;
                Ok(())
            }
            Err(_) => Ok(()),
        }
    }

    fn change(&mut self, dialer: bool, at: usize) {
        if let Some(byte) = self.ends(dialer).0.incoming.get_mut(at) {
            *byte ^= 1;
            self.touched = true;
        }
    }

    fn lose(&mut self, dialer: bool, count: usize) {
        let incoming = &mut self.ends(dialer).0.incoming;
        let count = count.min(incoming.len());
        incoming.drain(..count);
        self.touched |= count > 0;
    }

    /// With nobody on the path, everything sent arrives.
    fn settle(&mut self) -> Result<(), Broken> {
        // A handshake takes three turns each way at most, and what follows it one more.
        for _ in 0..5 {
            self.deliver(true, usize::MAX)?;
            self.deliver(false, usize::MAX)?;
        }
        if self.ends.iter().any(|end| !end.line.ended() && !end.incoming.is_empty()) {
            return Err("bytes are still under way");
        }
        if self.ends.iter().any(|end| !end.owed.is_empty()) {
            return Err("a message never arrived");
        }
        if !self.pairing {
            return self.settle_signs();
        }
        let both = self.ends.iter().all(|end| end.approved);
        if self.ends.iter().any(|end| end.line.ended() != both) {
            return Err("a line ended without both approvals, or went on after them");
        }
        Ok(())
    }

    /// Every sign that arrived is confirmed by the next one from the other end.
    fn settle_signs(&mut self) -> Result<(), Broken> {
        for dialer in [true, false, true] {
            self.sign(dialer)?;
            self.deliver(!dialer, usize::MAX)?;
        }
        let [dials, accepts] = &self.ends;
        if accepts.line.confirmed() != accepts.signs || dials.line.confirmed() + 1 != dials.signs {
            return Err("a sign of life was not confirmed");
        }
        Ok(())
    }
}
