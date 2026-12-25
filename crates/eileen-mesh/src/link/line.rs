//! One connection, from its first byte to its last.
//!
//! After the hello, everything on the wire is a frame: a two-byte length, most significant byte
//! first, and that many bytes. The first frames are the Noise handshake, each of one exact
//! length; the rest are records, each one Noise transport message whose first plain byte says
//! what it is. A message is cut into full parts and a last piece, so a flood of empty parts is
//! not a message.

use std::time::Duration;

use snow::{HandshakeState, TransportState};
use thiserror::Error;

use super::desk::Offer;
use super::hello::{self, Hello, Purpose};
use super::keys::{Fingerprint, KEY_BYTES, MachineKeys, PairingCode, PublicKey};
use super::noise::{self, Pattern};
use super::{LinkError, Split};

/// How long the other end has to finish the handshake and prove it.
pub const HANDSHAKE_DEADLINE: Duration = Duration::from_secs(10);
/// How long each of the two people has to approve a pairing, from when the machines found each
/// other. Whoever said yes first waits [`HANDSHAKE_DEADLINE`] longer, so that a yes of the last
/// second still arrives.
pub const APPROVAL_DEADLINE: Duration = Duration::from_secs(120);
/// The largest message either way.
pub const MAX_MESSAGE_BYTES: usize = 1024 * 1024;
/// The largest record, encrypted.
pub const MAX_RECORD_BYTES: usize = 16 * 1024;
/// The most pinned machines a listener tries against one connection.
pub const MAX_PEERS: usize = 16;

/// What Noise adds to a message: Poly1305's tag.
const TAG_BYTES: usize = 16;
/// What one record carries of a message.
const PART_BYTES: usize = MAX_RECORD_BYTES - TAG_BYTES - 1;
/// How many records one key encrypts. A key stolen later opens nothing sent before its turn.
const RECORDS_PER_KEY: u64 = 1024;
/// The largest handshake message: the second of `XXpsk3`.
const MAX_HANDSHAKE_BYTES: usize = 96;

/// Thirty-three bytes from the OS's generator, for one connection alone. It is moved into the
/// line, so it cannot serve two.
pub struct Fresh([u8; KEY_BYTES + 1]);

impl Fresh {
    /// Wraps bytes the caller just drew.
    #[must_use]
    pub const fn new(bytes: [u8; KEY_BYTES + 1]) -> Self {
        Self(bytes)
    }

    const fn split(self) -> ([u8; KEY_BYTES], u8) {
        let [ephemeral @ .., last] = self.0;
        (ephemeral, last)
    }
}

impl std::fmt::Debug for Fresh {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Fresh(..)")
    }
}

/// What the bytes that arrived amount to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Pairing: this machine holds the code. Show the [`super::Comparison`] of its key and this
    /// one's, and call [`Line::approve`] once this side's person saw the same at the other machine,
    /// or drop the line. Nothing may be pinned yet.
    Found {
        /// The other machine's key.
        machine: PublicKey,
        /// Whether its fingerprint was the one the QR code named. False when none was named.
        expected: bool,
    },
    /// Pairing: both sides approved. Pin this key, then close the socket.
    Paired(PublicKey),
    /// Linking: this pinned machine is at the other end now. Messages may flow.
    Up(PublicKey),
    /// A whole message.
    Message(Vec<u8>),
    /// The other end closed the line on purpose. A socket that ends without this was cut.
    Closed,
}

/// Why a message was not sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum SendError {
    /// The line is not up, or is a pairing line.
    #[error("the line is not up")]
    NotUp,
    /// The message is past [`MAX_MESSAGE_BYTES`].
    #[error("a message of {0} bytes is past the limit")]
    TooLarge(usize),
    /// The step does not fit the line's state.
    #[error("there is no pairing to approve")]
    NothingToApprove,
    /// The cipher refused, which ends the line.
    #[error("the message could not be encrypted")]
    Crypto,
}

/// One end of one connection.
pub struct Line {
    purpose: Purpose,
    state: State,
    deadline: Option<Duration>,
    unread: Vec<u8>,
}

enum State {
    /// The dialer waits for the listener's answer to its hello.
    Greeting(Box<Dialing>),
    /// A listener waits for a pinned machine's first message.
    ///
    /// One handshake per pinned machine, all with the same ephemeral key: only the one whose
    /// machine is calling ever writes with it.
    Trying(Vec<HandshakeState>),
    Shaking(Box<Shaking>),
    /// The handshake is done here; the other end has not proved the same.
    Proving {
        ciphers: Box<Ciphers>,
        expected: Option<Fingerprint>,
        /// Whether this end has not sent its own proof.
        owes: bool,
    },
    Approving {
        ciphers: Box<Ciphers>,
        ours: bool,
        theirs: bool,
    },
    Up {
        ciphers: Box<Ciphers>,
        message: Vec<u8>,
        signs: Signs,
    },
    Ended,
}

/// The signs of life each way. Records come in order and none can be left out, so both ends count
/// the same signs without numbering them.
#[derive(Debug, Clone, Copy, Default)]
struct Signs {
    /// How many this end gave.
    given: u64,
    /// How many of those the other end said that it heard.
    confirmed: u64,
    /// How many of the other end's came.
    heard: u64,
}

struct Dialing {
    keys: MachineKeys,
    ephemeral: [u8; KEY_BYTES],
    hello: Vec<u8>,
    whom: Whom,
}

enum Whom {
    Holder { code: PairingCode, expected: Option<Fingerprint> },
    Pinned(PublicKey),
}

struct Shaking {
    noise: HandshakeState,
    expected: Option<Fingerprint>,
    awaited: Awaited,
}

/// The handshake message that comes next. Each has one exact length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Awaited {
    /// `XXpsk3`'s first: an ephemeral key and a tag.
    PairFirst,
    /// Its second, `e, ee, s, es`.
    PairSecond,
    /// Its third, `s, se, psk`, the first the code protects.
    PairThird,
    /// Either message of `KK`.
    Link,
}

impl Awaited {
    const fn length(self) -> usize {
        match self {
            Self::PairFirst | Self::Link => KEY_BYTES + TAG_BYTES,
            Self::PairSecond => MAX_HANDSHAKE_BYTES,
            Self::PairThird => KEY_BYTES + 2 * TAG_BYTES,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Proof,
    Approval,
    Part,
    Last,
    Close,
    Sign,
}

impl Kind {
    const fn byte(self) -> u8 {
        match self {
            Self::Proof => 1,
            Self::Approval => 2,
            Self::Part => 3,
            Self::Last => 4,
            Self::Close => 5,
            Self::Sign => 6,
        }
    }

    const fn of(byte: u8) -> Option<Self> {
        match byte {
            1 => Some(Self::Proof),
            2 => Some(Self::Approval),
            3 => Some(Self::Part),
            4 => Some(Self::Last),
            5 => Some(Self::Close),
            6 => Some(Self::Sign),
            _ => None,
        }
    }
}

impl Line {
    /// Dials a machine to pair with it. `expected` is the fingerprint its QR code named, if this
    /// machine read one. The bytes are the first to write.
    #[must_use]
    pub fn dial_pairing(
        keys: &MachineKeys,
        code: PairingCode,
        expected: Option<Fingerprint>,
        fresh: Fresh,
        now: Duration,
    ) -> (Self, Vec<u8>) {
        Self::dial(Purpose::Pair, keys, Whom::Holder { code, expected }, fresh, now)
    }

    /// Dials the pinned machine `peer`. The bytes are the first to write.
    #[must_use]
    pub fn dial_link(
        keys: &MachineKeys,
        peer: PublicKey,
        fresh: Fresh,
        now: Duration,
    ) -> (Self, Vec<u8>) {
        Self::dial(Purpose::Link, keys, Whom::Pinned(peer), fresh, now)
    }

    fn dial(
        purpose: Purpose,
        keys: &MachineKeys,
        whom: Whom,
        fresh: Fresh,
        now: Duration,
    ) -> (Self, Vec<u8>) {
        let (ephemeral, random) = fresh.split();
        let hello = hello::open(purpose, random);
        let state = State::Greeting(Box::new(Dialing {
            keys: keys.copy(),
            ephemeral,
            hello: hello.clone(),
            whom,
        }));
        (Self::new(purpose, state, now), hello)
    }

    /// Answers a pairing hello with the offer [`super::Desk::offer`] gave. Write
    /// [`Hello::answer`] first. Once the line gives [`Event::Found`], [`Offer::claim`] it before
    /// anything more is written: the other end finds this machine with those bytes, so one that
    /// dials at several addresses at once finds it only where it got the code.
    pub fn accept_pairing(
        keys: &MachineKeys,
        hello: &Hello,
        offer: &Offer,
        fresh: Fresh,
        now: Duration,
    ) -> Result<Self, LinkError> {
        accepts(hello, Purpose::Pair)?;
        let key = offer.code().key();
        let (ephemeral, _) = fresh.split();
        let pattern = Pattern::Pair(&key);
        let noise = noise::handshake(&pattern, false, keys, ephemeral, &hello.prologue())?;
        let shaking = Shaking { noise, expected: offer.expected(), awaited: Awaited::PairFirst };
        Ok(Self::new(Purpose::Pair, State::Shaking(Box::new(shaking)), now))
    }

    /// Answers a link hello, for any of the pinned machines `peers`, of which the first
    /// [`MAX_PEERS`] are tried. Write [`Hello::answer`] first.
    pub fn accept_link(
        keys: &MachineKeys,
        hello: &Hello,
        peers: &[PublicKey],
        fresh: Fresh,
        now: Duration,
    ) -> Result<Self, LinkError> {
        accepts(hello, Purpose::Link)?;
        let (ephemeral, _) = fresh.split();
        let prologue = hello.prologue();
        let candidates = peers
            .iter()
            .take(MAX_PEERS)
            .map(|peer| noise::handshake(&Pattern::Link(peer), false, keys, ephemeral, &prologue))
            .collect::<Result<_, _>>()?;
        Ok(Self::new(Purpose::Link, State::Trying(candidates), now))
    }

    const fn new(purpose: Purpose, state: State, now: Duration) -> Self {
        let deadline = Some(now.saturating_add(HANDSHAKE_DEADLINE));
        Self { purpose, state, deadline, unread: Vec::new() }
    }

    /// Whether the line has ended, by an error or by a close.
    #[must_use]
    pub const fn ended(&self) -> bool {
        matches!(self.state, State::Ended)
    }

    /// When [`Line::tick`] must next be called, if at all.
    #[must_use]
    pub const fn deadline(&self) -> Option<Duration> {
        self.deadline
    }

    /// Ends the line if its deadline has passed by `now`.
    pub fn tick(&mut self, now: Duration) -> Result<(), LinkError> {
        if self.deadline.is_some_and(|deadline| now >= deadline) {
            self.end();
            return Err(LinkError::Late);
        }
        Ok(())
    }

    /// Takes the bytes that arrived at `now`, appends what to write to `out`, and returns what
    /// they amount to. An error ends the line: write nothing more and close the socket. The
    /// messages of a call that fails are lost with the line, as after a cut.
    pub fn receive(
        &mut self,
        bytes: &[u8],
        now: Duration,
        out: &mut Vec<u8>,
    ) -> Result<Vec<Event>, LinkError> {
        if self.ended() {
            return Err(LinkError::Ended);
        }
        self.tick(now)?;
        self.unread.extend_from_slice(bytes);
        let before = out.len();
        let read = self.read(now, out);
        if read.is_err() {
            out.truncate(before);
            self.end();
        }
        read
    }

    /// Approves the machine [`Event::Found`] named, because this side's person did.
    pub fn approve(&mut self, out: &mut Vec<u8>) -> Result<Option<Event>, SendError> {
        let State::Approving { ciphers, ours, theirs } = &mut self.state else {
            return Err(SendError::NothingToApprove);
        };
        if *ours {
            return Err(SendError::NothingToApprove);
        }
        *ours = true;
        let (sent, both, machine) =
            (ciphers.seal(Kind::Approval, &[], out), *theirs, ciphers.machine);
        self.sent(sent)?;
        if both {
            self.end();
        } else {
            let longer = |until: Duration| until.saturating_add(HANDSHAKE_DEADLINE);
            self.deadline = self.deadline.map(longer);
        }
        Ok(both.then_some(Event::Paired(machine)))
    }

    /// Appends `message`, encrypted, to `out`.
    pub fn send(&mut self, message: &[u8], out: &mut Vec<u8>) -> Result<(), SendError> {
        let State::Up { ciphers, .. } = &mut self.state else {
            return Err(SendError::NotUp);
        };
        if message.len() > MAX_MESSAGE_BYTES {
            return Err(SendError::TooLarge(message.len()));
        }
        let mut rest = message;
        let mut sent = Ok(());
        while let Some((part, after)) = rest.split_at_checked(PART_BYTES)
            && !after.is_empty()
            && sent.is_ok()
        {
            sent = ciphers.seal(Kind::Part, part, out);
            rest = after;
        }
        let sent = sent.and_then(|()| ciphers.seal(Kind::Last, rest, out));
        self.sent(sent)
    }

    /// Appends a sign of life. It also says how many of the other end's signs came, so that the
    /// other end learns how old what comes from it is by the time it is here ([`Line::confirmed`]).
    pub fn sign(&mut self, out: &mut Vec<u8>) -> Result<(), SendError> {
        let State::Up { ciphers, signs, .. } = &mut self.state else {
            return Err(SendError::NotUp);
        };
        signs.given = signs.given.saturating_add(1);
        let sent = ciphers.seal(Kind::Sign, &signs.heard.to_be_bytes(), out);
        self.sent(sent)
    }

    /// How many of this end's signs the other end said that it heard.
    #[must_use]
    pub const fn confirmed(&self) -> u64 {
        if let State::Up { signs, .. } = &self.state { signs.confirmed } else { 0 }
    }

    /// How many records of the other end's have opened. Bytes that merely came prove nothing:
    /// anybody on the path can send some.
    #[must_use]
    pub fn opened(&self) -> u64 {
        if let State::Up { ciphers, .. } = &self.state {
            ciphers.noise.receiving_nonce()
        } else {
            0
        }
    }

    /// Ends the line on purpose. What is appended to `out` tells the other end, when there is a
    /// way to.
    pub fn close(&mut self, out: &mut Vec<u8>) {
        if let State::Up { ciphers, .. } | State::Approving { ciphers, .. } = &mut self.state {
            let before = out.len();
            if ciphers.seal(Kind::Close, &[], out).is_err() {
                out.truncate(before);
            }
        }
        self.end();
    }

    fn sent(&mut self, sent: Result<(), LinkError>) -> Result<(), SendError> {
        sent.map_err(|_| {
            self.end();
            SendError::Crypto
        })
    }

    /// Drops every key and every unread byte.
    fn end(&mut self) {
        self.state = State::Ended;
        self.deadline = None;
        self.unread = Vec::new();
    }

    fn read(&mut self, now: Duration, out: &mut Vec<u8>) -> Result<Vec<Event>, LinkError> {
        let mut events = Vec::new();
        let unread = std::mem::take(&mut self.unread);
        let mut rest = unread.as_slice();
        if matches!(self.state, State::Greeting(_)) {
            let Some((_, length)) = hello::read_answer(rest)? else {
                self.unread = unread;
                return Ok(events);
            };
            let (answer, after) = rest.split_at_checked(length).ok_or(LinkError::Hello)?;
            self.answered(answer, out)?;
            rest = after;
        }
        while !self.ended() {
            let Some((frame, after)) = split_frame(rest, self.limits())? else {
                break;
            };
            rest = after;
            events.extend(self.frame(frame, now, out)?);
        }
        if !self.ended() {
            self.unread = rest.to_vec();
        }
        Ok(events)
    }

    /// The shortest and the longest frame that may come next.
    const fn limits(&self) -> (usize, usize) {
        match &self.state {
            State::Trying(_) => (Awaited::Link.length(), Awaited::Link.length()),
            State::Shaking(shaking) => (shaking.awaited.length(), shaking.awaited.length()),
            State::Greeting(_)
            | State::Proving { .. }
            | State::Approving { .. }
            | State::Up { .. }
            | State::Ended => (TAG_BYTES + 1, MAX_RECORD_BYTES),
        }
    }

    /// The listener answered the dialer's hello: the handshake starts.
    fn answered(&mut self, answer: &[u8], out: &mut Vec<u8>) -> Result<(), LinkError> {
        let State::Greeting(dialing) = std::mem::replace(&mut self.state, State::Ended) else {
            return Err(LinkError::Ended);
        };
        let Dialing { keys, ephemeral, hello, whom } = *dialing;
        let prologue = [hello.as_slice(), answer].concat();
        let start =
            |pattern: &Pattern<'_>| noise::handshake(pattern, true, &keys, ephemeral, &prologue);
        let (mut noise, expected, awaited) = match &whom {
            Whom::Holder { code, expected } => {
                (start(&Pattern::Pair(&code.key()))?, *expected, Awaited::PairSecond)
            }
            Whom::Pinned(peer) => (start(&Pattern::Link(peer))?, None, Awaited::Link),
        };
        shake(&mut noise, out)?;
        self.state = State::Shaking(Box::new(Shaking { noise, expected, awaited }));
        Ok(())
    }

    fn frame(
        &mut self,
        frame: &[u8],
        now: Duration,
        out: &mut Vec<u8>,
    ) -> Result<Option<Event>, LinkError> {
        match std::mem::replace(&mut self.state, State::Ended) {
            State::Trying(candidates) => {
                let noise = candidates
                    .into_iter()
                    .find_map(|mut noise| noise.read_message(frame, &mut []).ok().map(|_| noise))
                    .ok_or(LinkError::NotPaired)?;
                self.next(Shaking { noise, expected: None, awaited: Awaited::Link }, out)?;
                Ok(None)
            }
            State::Shaking(mut shaking) => {
                shaking.noise.read_message(frame, &mut []).map_err(|_| match shaking.awaited {
                    Awaited::PairThird => LinkError::WrongCode,
                    Awaited::PairFirst | Awaited::PairSecond | Awaited::Link => LinkError::Tampered,
                })?;
                self.next(*shaking, out)?;
                Ok(None)
            }
            State::Proving { mut ciphers, expected, owes } => {
                let proof = ciphers.open(frame);
                // An answerer without the code fails here, on its first record, not before.
                let (kind, data) = match self.purpose {
                    Purpose::Pair => proof.map_err(|_| LinkError::WrongCode)?,
                    Purpose::Link => proof?,
                };
                if kind != Kind::Proof || !data.is_empty() {
                    return Err(LinkError::Protocol("a record before the proof"));
                }
                if owes {
                    ciphers.seal(Kind::Proof, &[], out)?;
                }
                self.proved(ciphers, expected, now).map(Some)
            }
            State::Approving { mut ciphers, ours, theirs } => {
                let (kind, data) = ciphers.open(frame)?;
                match kind {
                    Kind::Approval if data.is_empty() && !theirs => {
                        let machine = ciphers.machine;
                        if ours {
                            self.end();
                            return Ok(Some(Event::Paired(machine)));
                        }
                        self.state = State::Approving { ciphers, ours, theirs: true };
                        Ok(None)
                    }
                    Kind::Close if data.is_empty() => {
                        self.end();
                        Ok(Some(Event::Closed))
                    }
                    Kind::Approval
                    | Kind::Close
                    | Kind::Proof
                    | Kind::Part
                    | Kind::Last
                    | Kind::Sign => {
                        Err(LinkError::Protocol("a record that has no place in a pairing"))
                    }
                }
            }
            State::Up { mut ciphers, mut message, mut signs } => {
                let (kind, data) = ciphers.open(frame)?;
                let event = if kind == Kind::Sign {
                    signs.hear(&data)?;
                    None
                } else {
                    take(&mut message, kind, &data)?
                };
                if event != Some(Event::Closed) {
                    self.state = State::Up { ciphers, message, signs };
                }
                Ok(event)
            }
            State::Greeting(_) | State::Ended => Err(LinkError::Ended),
        }
    }

    /// Goes on after a handshake message was read: writes the next, if it is this end's turn,
    /// and proves the handshake once it is finished here.
    fn next(&mut self, shaking: Shaking, out: &mut Vec<u8>) -> Result<(), LinkError> {
        let Shaking { mut noise, expected, awaited } = shaking;
        if !noise.is_handshake_finished() {
            shake(&mut noise, out)?;
        }
        if !noise.is_handshake_finished() {
            let awaited = match awaited {
                Awaited::PairFirst => Awaited::PairThird,
                Awaited::PairSecond | Awaited::PairThird | Awaited::Link => {
                    return Err(LinkError::Crypto);
                }
            };
            self.state = State::Shaking(Box::new(Shaking { noise, expected, awaited }));
            return Ok(());
        }
        let mut ciphers = Box::new(Ciphers::of(noise)?);
        // Whoever shows a code proves itself last, so that its caller can claim the code first.
        let owes = awaited == Awaited::PairThird;
        if !owes {
            ciphers.seal(Kind::Proof, &[], out)?;
        }
        self.state = State::Proving { ciphers, expected, owes };
        Ok(())
    }

    /// The other end finished the same handshake, now.
    fn proved(
        &mut self,
        ciphers: Box<Ciphers>,
        expected: Option<Fingerprint>,
        now: Duration,
    ) -> Result<Event, LinkError> {
        let machine = ciphers.machine;
        match self.purpose {
            Purpose::Link => {
                self.deadline = None;
                let (message, signs) = (Vec::new(), Signs::default());
                self.state = State::Up { ciphers, message, signs };
                Ok(Event::Up(machine))
            }
            Purpose::Pair => {
                if expected.is_some_and(|expected| expected != machine.fingerprint()) {
                    return Err(LinkError::WrongMachine);
                }
                self.deadline = Some(now.saturating_add(APPROVAL_DEADLINE));
                self.state = State::Approving { ciphers, ours: false, theirs: false };
                Ok(Event::Found { machine, expected: expected.is_some() })
            }
        }
    }
}

impl Signs {
    /// Takes the other end's next sign, which says how many of this end's it heard.
    fn hear(&mut self, data: &[u8]) -> Result<(), LinkError> {
        let confirmed = data.try_into().map(u64::from_be_bytes).ok();
        self.confirmed = confirmed
            .filter(|confirmed| (self.confirmed..=self.given).contains(confirmed))
            .ok_or(LinkError::Protocol("a sign that makes no sense"))?;
        self.heard = self.heard.saturating_add(1);
        Ok(())
    }
}

/// Takes one more record of `message` on a line that is up. After [`Event::Closed`] the line has
/// ended.
fn take(message: &mut Vec<u8>, kind: Kind, data: &[u8]) -> Result<Option<Event>, LinkError> {
    let whole = match kind {
        Kind::Part if data.len() == PART_BYTES => false,
        Kind::Last => true,
        Kind::Close if data.is_empty() && message.is_empty() => return Ok(Some(Event::Closed)),
        Kind::Part | Kind::Close | Kind::Proof | Kind::Approval | Kind::Sign => {
            return Err(LinkError::Protocol("a record that has no place in a message"));
        }
    };
    if message.len() + data.len() > MAX_MESSAGE_BYTES {
        return Err(LinkError::TooLarge);
    }
    message.extend_from_slice(data);
    Ok(whole.then(|| Event::Message(std::mem::take(message))))
}

impl std::fmt::Debug for Line {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = match &self.state {
            State::Greeting(_) => "greeting",
            State::Trying(_) => "trying",
            State::Shaking(_) => "shaking",
            State::Proving { .. } => "proving",
            State::Approving { .. } => "approving",
            State::Up { .. } => "up",
            State::Ended => "ended",
        };
        f.debug_struct("Line")
            .field("purpose", &self.purpose)
            .field("state", &state)
            .finish_non_exhaustive()
    }
}

/// The two ciphers of a finished handshake.
struct Ciphers {
    noise: TransportState,
    machine: PublicKey,
}

impl Ciphers {
    fn of(noise: HandshakeState) -> Result<Self, LinkError> {
        let noise = noise.into_transport_mode().map_err(|_| LinkError::Crypto)?;
        let machine = noise.get_remote_static().and_then(|key| key.try_into().ok());
        let machine = PublicKey::from_bytes(machine.ok_or(LinkError::Crypto)?);
        Ok(Self { noise, machine })
    }

    fn seal(&mut self, kind: Kind, data: &[u8], out: &mut Vec<u8>) -> Result<(), LinkError> {
        let mut plain = Vec::with_capacity(data.len() + 1);
        plain.push(kind.byte());
        plain.extend_from_slice(data);
        let mut sealed = vec![0; plain.len() + TAG_BYTES];
        self.noise.write_message(&plain, &mut sealed).map_err(|_| LinkError::Crypto)?;
        if self.noise.sending_nonce().is_multiple_of(RECORDS_PER_KEY) {
            self.noise.rekey_outgoing();
        }
        push_frame(&sealed, out)
    }

    fn open(&mut self, frame: &[u8]) -> Result<(Kind, Vec<u8>), LinkError> {
        let mut plain = vec![0; frame.len()];
        let length = self.noise.read_message(frame, &mut plain).map_err(|_| LinkError::Tampered)?;
        if self.noise.receiving_nonce().is_multiple_of(RECORDS_PER_KEY) {
            self.noise.rekey_incoming();
        }
        plain.truncate(length);
        let kind = plain.first().copied().and_then(Kind::of);
        let kind = kind.ok_or(LinkError::Protocol("a record of an unknown kind"))?;
        plain.remove(0);
        Ok((kind, plain))
    }
}

/// Whether `hello` asks for this, in a version spoken here.
fn accepts(hello: &Hello, purpose: Purpose) -> Result<(), LinkError> {
    if hello.purpose() != purpose {
        return Err(LinkError::Protocol("a hello for another purpose"));
    }
    hello.version().map(|_| ()).ok_or(LinkError::NoCommonVersion)
}

/// Writes this end's next handshake message, with no payload: a first message can be replayed,
/// so none carries a command.
fn shake(noise: &mut HandshakeState, out: &mut Vec<u8>) -> Result<(), LinkError> {
    let mut message = [0; MAX_HANDSHAKE_BYTES];
    let length = noise.write_message(&[], &mut message).map_err(|_| LinkError::Crypto)?;
    push_frame(message.get(..length).ok_or(LinkError::Crypto)?, out)
}

fn push_frame(frame: &[u8], out: &mut Vec<u8>) -> Result<(), LinkError> {
    let length = u16::try_from(frame.len()).map_err(|_| LinkError::TooLarge)?;
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(frame);
    Ok(())
}

/// The frame `bytes` start with and what follows it, once all of it is there. A length outside
/// the limits is refused before its frame arrives.
fn split_frame(bytes: &[u8], (shortest, longest): (usize, usize)) -> Result<Split<'_>, LinkError> {
    let Some((length, rest)) = bytes.split_first_chunk() else {
        return Ok(None);
    };
    let length = usize::from(u16::from_be_bytes(*length));
    if length > longest {
        return Err(LinkError::TooLarge);
    }
    if length < shortest {
        return Err(LinkError::Protocol("a frame too short for what comes next"));
    }
    Ok(rest.split_at_checked(length))
}
