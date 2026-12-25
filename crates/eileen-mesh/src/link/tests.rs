use std::time::Duration;

use snow::resolvers::CryptoResolver as _;
use snow::{Builder, HandshakeState, TransportState};

use super::*;

const T0: Duration = Duration::from_secs(1000);
const SECOND: Duration = Duration::from_secs(1);
/// What a full part carries: a record less its tag and its kind.
const PART: usize = MAX_RECORD_BYTES - 17;

fn keys(seed: u8) -> MachineKeys {
    MachineKeys::from_secret([seed; 32]).unwrap()
}

fn fresh(seed: u8) -> Fresh {
    Fresh::new([seed; 33])
}

fn code() -> PairingCode {
    PairingCode::from_random(*b"twenty random bytes!")
}

fn offer(code: PairingCode, expected: Option<Fingerprint>) -> Offer {
    let mut desk = Desk::default();
    desk.open(code, expected, T0);
    desk.offer(T0).unwrap()
}

/// Two ends and the bytes under way to each.
struct Pair {
    dialer: Line,
    listener: Line,
    to_dialer: Vec<u8>,
    to_listener: Vec<u8>,
}

type Outcome = Result<Vec<Event>, LinkError>;

impl Pair {
    fn pairing(typed: PairingCode, dialer_expects: Option<Fingerprint>, offer: &Offer) -> Self {
        let (dialer, sent) = Line::dial_pairing(&keys(1), typed, dialer_expects, fresh(11), T0);
        let (hello, read) = Hello::read(&sent).unwrap().unwrap();
        assert_eq!((hello.purpose(), read), (Purpose::Pair, sent.len()), "a pairing hello, whole");
        let listener = Line::accept_pairing(&keys(2), &hello, offer, fresh(12), T0).unwrap();
        Self { dialer, listener, to_dialer: hello.answer(), to_listener: Vec::new() }
    }

    fn linking(dialer: u8, pinned_by_dialer: u8, pinned_by_listener: &[u8]) -> Self {
        let (line, sent) =
            Line::dial_link(&keys(dialer), keys(pinned_by_dialer).public(), fresh(11), T0);
        let (hello, _) = Hello::read(&sent).unwrap().unwrap();
        let peers: Vec<_> = pinned_by_listener.iter().map(|seed| keys(*seed).public()).collect();
        let listener = Line::accept_link(&keys(2), &hello, &peers, fresh(12), T0).unwrap();
        Self { dialer: line, listener, to_dialer: hello.answer(), to_listener: Vec::new() }
    }

    fn up() -> Self {
        let mut pair = Self::linking(1, 2, &[1]);
        let (dialer, listener) = pair.run();
        assert_eq!(dialer, Ok(vec![Event::Up(keys(2).public())]), "the dialer is up");
        assert_eq!(listener, Ok(vec![Event::Up(keys(1).public())]), "the listener is up");
        pair
    }

    fn step_dialer(&mut self) -> Outcome {
        let bytes = std::mem::take(&mut self.to_dialer);
        self.dialer.receive(&bytes, T0, &mut self.to_listener)
    }

    fn step_listener(&mut self) -> Outcome {
        let bytes = std::mem::take(&mut self.to_listener);
        self.listener.receive(&bytes, T0, &mut self.to_dialer)
    }

    /// Carries bytes until none are under way or an end fails.
    fn run(&mut self) -> (Outcome, Outcome) {
        let (mut dialer, mut listener) = (Ok(Vec::new()), Ok(Vec::new()));
        while !self.to_dialer.is_empty() || !self.to_listener.is_empty() {
            if !self.to_dialer.is_empty() {
                let more = self.step_dialer();
                extend(&mut dialer, more);
            }
            if !self.to_listener.is_empty() {
                let more = self.step_listener();
                extend(&mut listener, more);
            }
        }
        (dialer, listener)
    }
}

/// Adds `more` to what an end said, keeping its first error.
fn extend(all: &mut Outcome, more: Outcome) {
    match (all.as_mut(), more) {
        (Ok(events), Ok(more)) => events.extend(more),
        (Ok(_), Err(error)) => *all = Err(error),
        (Err(_), _) => {}
    }
}

fn found(seed: u8, expected: bool) -> Vec<Event> {
    vec![Event::Found { machine: keys(seed).public(), expected }]
}

fn frames(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut frames = Vec::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        let length = usize::from(u16::from_be_bytes([rest[0], rest[1]]));
        frames.push(rest[..length + 2].to_vec());
        rest = &rest[length + 2..];
    }
    frames
}

/// Another program at the other end: `snow` by hand, which says whatever a test wants.
struct Stranger(TransportState);

impl Stranger {
    /// Links with a listener that pins machine 1, as that machine.
    fn linked() -> (Self, Line) {
        let hello = [MAGIC.as_slice(), &[3, 2, 1, 1]].concat();
        let (read, _) = Hello::read(&hello).unwrap().unwrap();
        let mut listener =
            Line::accept_link(&keys(2), &read, &[keys(1).public()], fresh(12), T0).unwrap();
        let prologue = [hello, read.answer()].concat();
        let secret = [1; 32];
        let peer = keys(2).public();
        let mut noise = Builder::with_resolver(
            "Noise_KK_25519_ChaChaPoly_BLAKE2s".parse().unwrap(),
            Box::new(noise::Suite { ephemeral: [33; 32] }),
        )
        .local_private_key(&secret)
        .unwrap()
        .remote_public_key(peer.as_bytes())
        .unwrap()
        .prologue(&prologue)
        .unwrap()
        .build_initiator()
        .unwrap();
        let mut answer = Vec::new();
        let first = write(&mut noise);
        assert_eq!(listener.receive(&first, T0, &mut answer), Ok(Vec::new()), "not up yet");
        noise.read_message(&frames(&answer)[0][2..], &mut []).unwrap();
        (Self(noise.into_transport_mode().unwrap()), listener)
    }

    fn up() -> (Self, Line) {
        let (mut stranger, mut listener) = Self::linked();
        let up = listener.receive(&stranger.record(1, &[]), T0, &mut Vec::new());
        assert_eq!(up, Ok(vec![Event::Up(keys(1).public())]), "its proof brings the line up");
        (stranger, listener)
    }

    /// Pairs as machine 1 with a listener that offers [`code`], up to where both people are
    /// asked.
    fn pairing() -> (Self, Line) {
        let hello = [MAGIC.as_slice(), &[3, 1, 1, 1]].concat();
        let (read, _) = Hello::read(&hello).unwrap().unwrap();
        let offer = offer(code(), None);
        let mut listener = Line::accept_pairing(&keys(2), &read, &offer, fresh(12), T0).unwrap();
        let prologue = [hello, read.answer()].concat();
        let (secret, key) = ([1; 32], code().key());
        let mut noise = Builder::with_resolver(
            "Noise_XXpsk3_25519_ChaChaPoly_BLAKE2s".parse().unwrap(),
            Box::new(noise::Suite { ephemeral: [33; 32] }),
        )
        .local_private_key(&secret)
        .unwrap()
        .psk(3, &key)
        .unwrap()
        .prologue(&prologue)
        .unwrap()
        .build_initiator()
        .unwrap();
        let mut answer = Vec::new();
        listener.receive(&write(&mut noise), T0, &mut answer).unwrap();
        noise.read_message(&frames(&answer)[0][2..], &mut []).unwrap();
        listener.receive(&write(&mut noise), T0, &mut Vec::new()).unwrap();
        let mut stranger = Self(noise.into_transport_mode().unwrap());
        let heard = listener.receive(&stranger.record(1, &[]), T0, &mut Vec::new());
        assert_eq!(heard, Ok(found(1, false)), "its proof names it");
        (stranger, listener)
    }

    fn record(&mut self, kind: u8, data: &[u8]) -> Vec<u8> {
        let plain = [&[kind], data].concat();
        let mut sealed = vec![0; plain.len() + 16];
        self.0.write_message(&plain, &mut sealed).unwrap();
        framed(&sealed)
    }
}

fn write(noise: &mut HandshakeState) -> Vec<u8> {
    let mut message = [0; 96];
    let length = noise.write_message(&[], &mut message).unwrap();
    framed(&message[..length])
}

fn framed(frame: &[u8]) -> Vec<u8> {
    [&u16::try_from(frame.len()).unwrap().to_be_bytes(), frame].concat()
}

#[test]
fn a_code_reads_back_however_a_person_types_it() {
    let code = code();
    let text = code.text();
    assert_eq!(text.len(), CODE_CHARS + 3, "four groups of five: {text}");
    assert_eq!(PairingCode::parse(&text), Ok(code.clone()), "as shown");
    let loose = text.to_lowercase().replace('-', "  ").replace('0', "o").replace('1', "l");
    assert_eq!(PairingCode::parse(&loose), Ok(code), "in lower case, with spaces and look-alikes");

    let zero_one = PairingCode::parse("OIL01-OIL01-OIL01-OIL01").unwrap();
    assert_eq!(zero_one.text(), "01101-01101-01101-01101", "look-alikes have one spelling");
    let short = PairingCode::parse("ABCDE");
    assert_eq!(short, Err(TextError::Length { wanted: CODE_CHARS }), "too short");
    let long = PairingCode::parse(&format!("{text}A"));
    assert_eq!(long, Err(TextError::Length { wanted: CODE_CHARS }), "too long");
    assert_eq!(PairingCode::parse("U"), Err(TextError::Character('U')), "U is never used");
}

#[test]
fn a_fingerprint_reads_back_and_differs_between_machines() {
    let fingerprint = keys(1).public().fingerprint();
    assert_eq!(Fingerprint::parse(&fingerprint.to_string()), Ok(fingerprint), "as shown");
    assert_ne!(fingerprint, keys(2).public().fingerprint(), "another machine's");
}

#[test]
fn two_machines_show_one_value_that_takes_both_keys() {
    let [one, two, three] = [1, 2, 3].map(|seed| keys(seed).public());
    let shown = Comparison::of(one, two);
    assert_eq!(shown, Comparison::of(two, one), "each of the two makes the same");
    // Another release has to show it too.
    assert_eq!(shown.to_string(), "PDHBC-CXVDA-XC3WZ-ZQX59-S4TJH");
    for (here, there) in [(one, three), (three, two), (one, one), (two, two)] {
        assert_ne!(Comparison::of(here, there), shown, "one of the keys alone does not give it");
    }
    let own = [one, two].map(|key| key.fingerprint().to_string());
    assert!(!own.contains(&shown.to_string()), "it is nobody's fingerprint");
}

#[test]
fn nothing_secret_is_printed() {
    let shown = format!("{:?} {:?} {:?}", keys(7), code(), offer(code(), None));
    assert!(!shown.contains(&code().text()), "the code: {shown}");
    assert!(!shown.contains("7, 7, 7"), "the secret key: {shown}");
    assert_eq!(format!("{:?}", fresh(9)), "Fresh(..)", "the ephemeral key");
}

#[test]
fn two_machines_pair_only_when_both_people_approve() {
    let mut pair = Pair::pairing(code(), None, &offer(code(), None));
    assert_eq!(pair.run(), (Ok(found(2, false)), Ok(found(1, false))), "each finds the other");
    assert_eq!(pair.dialer.approve(&mut pair.to_listener), Ok(None), "one approval pins nothing");
    assert_eq!(pair.step_listener(), Ok(Vec::new()), "nor at the other end");
    let paired = pair.listener.approve(&mut pair.to_dialer);
    assert_eq!(paired, Ok(Some(Event::Paired(keys(1).public()))), "the second approval pairs");
    assert_eq!(pair.step_dialer(), Ok(vec![Event::Paired(keys(2).public())]), "at both ends");
    assert!(pair.dialer.ended() && pair.listener.ended(), "a pairing line carries nothing else");
}

#[test]
fn a_refused_pairing_closes_and_pins_nothing() {
    let mut pair = Pair::pairing(code(), None, &offer(code(), None));
    pair.run().0.unwrap();
    assert_eq!(pair.dialer.approve(&mut pair.to_listener), Ok(None), "the dialer's person agrees");
    pair.listener.close(&mut pair.to_dialer);
    assert_eq!(pair.step_dialer(), Ok(vec![Event::Closed]), "the other end is told");
    assert_eq!(
        pair.dialer.approve(&mut pair.to_listener),
        Err(SendError::NothingToApprove),
        "nothing is left to approve"
    );
}

#[test]
fn a_pairing_line_sends_no_message_and_takes_one_approval_each() {
    let mut pair = Pair::pairing(code(), None, &offer(code(), None));
    let early = pair.dialer.approve(&mut pair.to_listener);
    assert_eq!(early, Err(SendError::NothingToApprove), "nobody was found yet");
    pair.run().0.unwrap();
    assert_eq!(pair.dialer.send(b"run", &mut pair.to_listener), Err(SendError::NotUp), "no work");
    assert_eq!(pair.dialer.sign(&mut pair.to_listener), Err(SendError::NotUp), "nor signs");
    pair.dialer.approve(&mut pair.to_listener).unwrap();
    let twice = pair.dialer.approve(&mut pair.to_listener);
    assert_eq!(twice, Err(SendError::NothingToApprove), "one approval each");
}

#[test]
fn a_wrong_code_finds_nobody_at_either_end() {
    let wrong = PairingCode::from_random([9; CODE_CHARS]);
    let mut pair = Pair::pairing(wrong, None, &offer(code(), None));
    let (dialer, listener) = pair.run();
    assert_eq!(listener, Err(LinkError::WrongCode), "the listener refuses the third message");
    assert_eq!(dialer, Ok(Vec::new()), "the dialer never names a machine");
}

#[test]
fn a_listener_without_the_code_is_never_named_to_the_dialer() {
    // The impostor answers with its own key, then guesses the records it cannot encrypt.
    let mut pair = Pair::pairing(code(), None, &offer(PairingCode::from_random([9; 20]), None));
    pair.step_dialer().unwrap();
    pair.step_listener().unwrap();
    assert_eq!(pair.step_dialer(), Ok(Vec::new()), "the second message proves nothing yet");
    pair.to_dialer = framed(&[0; 17]);
    assert_eq!(pair.step_dialer(), Err(LinkError::WrongCode), "a made-up proof");
}

#[test]
fn whoever_shows_the_code_proves_itself_last() {
    let mut pair = Pair::pairing(code(), None, &offer(code(), None));
    pair.step_dialer().unwrap();
    pair.step_listener().unwrap();
    pair.step_dialer().unwrap();
    let [third, proof] = &*frames(&pair.to_listener) else { panic!("a message and a proof") };
    let mut out = Vec::new();
    assert_eq!(pair.listener.receive(third, T0, &mut out), Ok(Vec::new()), "nobody is named yet");
    assert!(out.is_empty(), "the code may still be used up elsewhere");
    assert_eq!(pair.listener.receive(proof, T0, &mut out), Ok(found(1, false)));
    assert_eq!(pair.dialer.receive(&out, T0, &mut Vec::new()), Ok(found(2, false)));
}

#[test]
fn the_fingerprint_from_a_qr_code_must_match() {
    let (one, two) = (keys(1).public().fingerprint(), keys(2).public().fingerprint());
    let mut right = Pair::pairing(code(), Some(two), &offer(code(), Some(one)));
    assert_eq!(right.run(), (Ok(found(2, true)), Ok(found(1, true))), "both match");
    let mut wrong = Pair::pairing(code(), Some(one), &offer(code(), None));
    assert_eq!(wrong.run().0, Err(LinkError::WrongMachine), "the dialer read another machine's");
    let mut wrong = Pair::pairing(code(), None, &offer(code(), Some(two)));
    assert_eq!(wrong.run().1, Err(LinkError::WrongMachine), "the listener expects another");
}

#[test]
fn a_code_serves_one_machine_within_its_minute() {
    let mut desk = Desk::default();
    assert!(desk.offer(T0).is_none(), "nothing offered");
    desk.open(code(), None, T0);
    assert!(desk.offer(T0 + CODE_LIFETIME).is_none(), "the code is a minute old");
    let tries = [(); 3].map(|()| desk.offer(T0).unwrap());
    assert_eq!(tries.map(|offer| offer.claim()), [true, false, false], "the first that proves it");
    assert!(desk.offer(T0).is_none(), "it is used up");

    // Neither a withdrawn offer nor one that another replaced serves a connection that has it.
    for replaced in [false, true] {
        desk.open(code(), None, T0);
        let offer = desk.offer(T0).unwrap();
        if replaced {
            desk.open(code(), None, T0);
        } else {
            desk.withdraw();
        }
        assert!(!offer.claim(), "replaced: {replaced}");
        assert_eq!(desk.offer(T0).is_some(), replaced);
    }
}

#[test]
fn a_listener_knows_which_pinned_machine_calls_without_being_told() {
    let mut pair = Pair::linking(1, 2, &[5, 4, 1, 3]);
    let public = keys(1).public();
    pair.step_dialer().unwrap();
    let first = pair.to_listener.clone();
    assert!(!first.windows(32).any(|w| w == public.as_bytes()), "its key is not on the wire");
    assert_eq!(pair.run().1, Ok(vec![Event::Up(public)]), "the listener names it");
}

#[test]
fn an_unpaired_machine_and_a_wrong_listener_do_not_link() {
    let mut stranger = Pair::linking(6, 2, &[1, 3]);
    assert_eq!(stranger.run().1, Err(LinkError::NotPaired), "the dialer is not pinned");
    let mut nobody = Pair::linking(1, 2, &[]);
    assert_eq!(nobody.run().1, Err(LinkError::NotPaired), "nobody is pinned");
    let mut elsewhere = Pair::linking(1, 3, &[1]);
    assert_eq!(elsewhere.run().1, Err(LinkError::NotPaired), "the dialer wanted another machine");
    let many: Vec<u8> = (20..36).chain([1]).collect();
    assert_eq!(many.len(), MAX_PEERS + 1, "one past the limit");
    assert_eq!(Pair::linking(1, 2, &many).run().1, Err(LinkError::NotPaired), "never tried");
}

#[test]
fn a_replayed_connection_never_comes_up() {
    let mut pair = Pair::linking(1, 2, &[1]);
    let (_, hello) = Line::dial_link(&keys(1), keys(2).public(), fresh(11), T0);
    pair.step_dialer().unwrap();
    let mut recorded = pair.to_listener.clone();
    pair.step_listener().unwrap();
    pair.step_dialer().unwrap();
    pair.dialer.send(b"start an agent", &mut pair.to_listener).unwrap();
    recorded.extend(&pair.to_listener);
    let real = pair.step_listener().unwrap();
    assert_eq!(real.len(), 2, "the real connection comes up and carries its message");

    let (hello, _) = Hello::read(&hello).unwrap().unwrap();
    let mut listener =
        Line::accept_link(&keys(2), &hello, &[keys(1).public()], fresh(99), T0).unwrap();
    let replayed = listener.receive(&recorded, T0, &mut Vec::new());
    assert_eq!(replayed, Err(LinkError::Tampered), "the same bytes against a new ephemeral key");
}

#[test]
fn a_changed_byte_anywhere_before_the_proof_brings_nothing_up() {
    // The dialer's bytes, then the listener's, each with one bit flipped in turn.
    for at in 0.. {
        let mut pair = Pair::linking(1, 2, &[1]);
        pair.step_dialer().unwrap();
        let Some(byte) = pair.to_listener.get_mut(at) else {
            assert_eq!(at, 50, "every byte of the first message");
            break;
        };
        *byte ^= 1;
        let heard = pair.step_listener();
        assert_ne!(heard, Ok(vec![Event::Up(keys(1).public())]), "byte {at} to the listener");
        assert!(pair.to_dialer.is_empty(), "byte {at}: a listener answers no broken message");
    }
    for at in 0.. {
        let mut pair = Pair::linking(1, 2, &[1]);
        pair.step_dialer().unwrap();
        pair.step_listener().unwrap();
        let Some(byte) = pair.to_dialer.get_mut(at) else {
            assert_eq!(at, 69, "every byte of the second message and the proof");
            break;
        };
        *byte ^= 1;
        let heard = pair.step_dialer();
        assert_ne!(heard, Ok(vec![Event::Up(keys(2).public())]), "byte {at} to the dialer");
    }
}

#[test]
fn an_edited_hello_or_answer_fails_the_handshake() {
    let (mut dialer, sent) = Line::dial_link(&keys(1), keys(2).public(), fresh(11), T0);
    let mut edited = sent;
    let last = edited.len() - 2;
    edited[last] ^= 1;
    let (hello, _) = Hello::read(&edited).unwrap().unwrap();
    assert_eq!(hello.version(), Some(1), "the edit is no error by itself");
    let mut listener =
        Line::accept_link(&keys(2), &hello, &[keys(1).public()], fresh(12), T0).unwrap();
    let mut first = Vec::new();
    dialer.receive(&hello.answer(), T0, &mut first).unwrap();
    let heard = listener.receive(&first, T0, &mut Vec::new());
    assert_eq!(heard, Err(LinkError::NotPaired), "the two prologues differ");

    let mut pair = Pair::linking(1, 2, &[1]);
    pair.to_dialer = [MAGIC.as_slice(), &[2, 1, 0]].concat();
    assert_eq!(pair.run().1, Err(LinkError::NotPaired), "bytes added to the answer");
}

#[test]
fn newer_versions_and_fields_are_passed_over() {
    let newer = [MAGIC.as_slice(), &[8, 2, 3, 200, 1, 7, 42, 42, 42]].concat();
    let (hello, read) = Hello::read(&newer).unwrap().unwrap();
    assert_eq!((hello.version(), read), (Some(1), newer.len()), "the shared version is found");
    for end in 0..newer.len() {
        assert_eq!(Hello::read(&newer[..end]), Ok(None), "{end} bytes ask for more");
    }

    let only_newer = [MAGIC.as_slice(), &[4, 2, 2, 200, 7]].concat();
    let (hello, _) = Hello::read(&only_newer).unwrap().unwrap();
    assert_eq!(hello.version(), None, "no version in common");
    let refused = Line::accept_link(&keys(2), &hello, &[], fresh(12), T0).err();
    assert_eq!(refused, Some(LinkError::NoCommonVersion), "the listener does not go on");
    let mut pair = Pair::linking(1, 2, &[1]);
    pair.to_dialer = hello.answer();
    assert_eq!(pair.step_dialer(), Err(LinkError::NoCommonVersion), "and the dialer is told");
}

#[test]
fn every_dialer_offers_a_version_nobody_knows() {
    let (_, sent) = Line::dial_link(&keys(1), keys(2).public(), fresh(0x35), T0);
    assert_eq!(sent, [MAGIC.as_slice(), &[4, 2, 2, 0xf5, 1]].concat(), "0xf0 to 0xff, then 1");
}

#[test]
fn another_protocol_is_refused_at_its_first_wrong_byte() {
    assert_eq!(Hello::read(b"G"), Err(LinkError::Hello), "an HTTP request");
    let huge = [MAGIC.as_slice(), &[65]].concat();
    assert_eq!(Hello::read(&huge), Err(LinkError::Hello), "a body past its limit");
    for body in [&[][..], &[2], &[9, 1, 1], &[2, 5, 1]] {
        let length = u8::try_from(body.len()).unwrap();
        let bad = [MAGIC.as_slice(), &[length], body].concat();
        assert_eq!(Hello::read(&bad), Err(LinkError::Hello), "{body:?}");
    }
    let mut pair = Pair::linking(1, 2, &[1]);
    pair.to_dialer = [MAGIC.as_slice(), &[1, 0xf5]].concat();
    assert_eq!(pair.step_dialer(), Err(LinkError::Hello), "a version that was never offered");
}

#[test]
fn a_hello_serves_only_its_own_purpose() {
    let (_, sent) = Line::dial_link(&keys(1), keys(2).public(), fresh(11), T0);
    let (hello, _) = Hello::read(&sent).unwrap().unwrap();
    let refused = Line::accept_pairing(&keys(2), &hello, &offer(code(), None), fresh(12), T0);
    assert!(matches!(refused, Err(LinkError::Protocol(_))), "a paired machine does not pair");
}

#[test]
fn messages_of_every_size_arrive_whole_in_order_in_any_pieces() {
    let mut pair = Pair::up();
    let sizes = [0, 1, PART - 1, PART, PART + 1, 2 * PART, 3 * PART + 7, MAX_MESSAGE_BYTES];
    let messages: Vec<Vec<u8>> =
        sizes.iter().map(|size| (0..=250).cycle().take(*size).collect()).collect();
    for message in &messages {
        pair.dialer.send(message, &mut pair.to_listener).unwrap();
        pair.listener.send(message, &mut pair.to_dialer).unwrap();
    }
    let mut events = Vec::new();
    for piece in std::mem::take(&mut pair.to_listener).chunks(4999) {
        events.extend(pair.listener.receive(piece, T0, &mut Vec::new()).unwrap());
    }
    let expected: Vec<_> = messages.into_iter().map(Event::Message).collect();
    assert!(events == expected, "to the listener, in pieces");
    assert!(pair.step_dialer() == Ok(expected), "to the dialer, at once");
}

#[test]
fn a_handshake_arrives_one_byte_at_a_time() {
    let mut pair = Pair::linking(1, 2, &[1]);
    let mut events = Vec::new();
    while !pair.to_dialer.is_empty() || !pair.to_listener.is_empty() {
        for byte in std::mem::take(&mut pair.to_dialer) {
            events.extend(pair.dialer.receive(&[byte], T0, &mut pair.to_listener).unwrap());
        }
        for byte in std::mem::take(&mut pair.to_listener) {
            events.extend(pair.listener.receive(&[byte], T0, &mut pair.to_dialer).unwrap());
        }
    }
    let up = [2, 1].map(|seed| Event::Up(keys(seed).public()));
    assert_eq!(events, up, "both come up");
}

#[test]
fn a_message_past_the_limit_is_not_sent_and_the_line_stays_up() {
    let mut pair = Pair::up();
    let large = vec![0; MAX_MESSAGE_BYTES + 1];
    let refused = pair.dialer.send(&large, &mut pair.to_listener);
    assert_eq!(refused, Err(SendError::TooLarge(large.len())), "refused");
    assert!(pair.to_listener.is_empty(), "nothing of it was sent");
    pair.dialer.send(b"next", &mut pair.to_listener).unwrap();
    assert_eq!(pair.step_listener(), Ok(vec![Event::Message(b"next".to_vec())]), "still up");
}

#[test]
fn a_sign_of_life_says_how_many_of_the_other_ends_came() {
    let mut pair = Pair::up();
    let before = pair.listener.opened();
    for _ in 0..3 {
        pair.dialer.sign(&mut pair.to_listener).unwrap();
    }
    assert_eq!(pair.step_listener(), Ok(Vec::new()), "nothing the caller has to hear");
    assert_eq!((pair.listener.opened(), pair.dialer.confirmed()), (before + 3, 0));
    pair.listener.sign(&mut pair.to_dialer).unwrap();
    pair.step_dialer().unwrap();
    assert_eq!((pair.dialer.confirmed(), pair.listener.confirmed()), (3, 0), "all three came");
    pair.to_listener = vec![0x40, 0];
    assert_eq!(pair.step_listener(), Ok(Vec::new()));
    assert_eq!(pair.listener.opened(), before + 3, "a record counts only once it has opened");

    let (mut stranger, mut listener) = Stranger::up();
    let mut hears = |stranger: &mut Stranger, kind, data: &[u8]| {
        listener.receive(&stranger.record(kind, data), T0, &mut Vec::new())
    };
    assert_eq!(hears(&mut stranger, 3, &[7; PART]), Ok(Vec::new()));
    assert_eq!(hears(&mut stranger, 6, &[0; 8]), Ok(Vec::new()), "between two parts");
    let whole = [&[7; PART][..], b"end"].concat();
    assert_eq!(hears(&mut stranger, 4, b"end"), Ok(vec![Event::Message(whole)]));
    for _ in 0..2 {
        listener.sign(&mut Vec::new()).unwrap();
    }
    let confirm = |stranger: &mut Stranger, count: u64| stranger.record(6, &count.to_be_bytes());
    let two = listener.receive(&confirm(&mut stranger, 2), T0, &mut Vec::new());
    assert_eq!((two, listener.confirmed()), (Ok(Vec::new()), 2));
    let fewer = listener.receive(&confirm(&mut stranger, 1), T0, &mut Vec::new());
    assert!(matches!(fewer, Err(LinkError::Protocol(_))), "it takes nothing back: {fewer:?}");
    assert_eq!(listener.sign(&mut Vec::new()), Err(SendError::NotUp), "the line has ended");
}

#[test]
fn keys_change_every_1024_records_at_both_ends() {
    let mut pair = Pair::up();
    // The proof was the first record under this key, so 1023 more use it up.
    for n in 0..3000_u32 {
        pair.dialer.send(&n.to_be_bytes(), &mut pair.to_listener).unwrap();
    }
    let events = pair.step_listener().unwrap();
    assert_eq!(events.len(), 3000, "both ends change keys at the same record");

    let (mut stranger, mut listener) = Stranger::up();
    for n in 1..1024 {
        let heard = listener.receive(&stranger.record(4, &[]), T0, &mut Vec::new());
        assert_eq!(heard, Ok(vec![Event::Message(Vec::new())]), "record {n} under the first key");
    }
    let stale = listener.receive(&stranger.record(4, &[]), T0, &mut Vec::new());
    assert_eq!(stale, Err(LinkError::Tampered), "a sender that keeps the old key is refused");
}

#[test]
fn a_dropped_repeated_or_reordered_record_ends_the_line() {
    let orders: [&[usize]; 3] = [&[1], &[0, 0], &[1, 0]];
    for order in orders {
        let mut pair = Pair::up();
        pair.dialer.send(b"one", &mut pair.to_listener).unwrap();
        pair.dialer.send(b"two", &mut pair.to_listener).unwrap();
        let records = frames(&pair.to_listener);
        pair.to_listener = order.iter().flat_map(|n| records[*n].clone()).collect();
        assert_eq!(pair.step_listener(), Err(LinkError::Tampered), "order {order:?}");
        pair.to_listener = records.concat();
        assert_eq!(pair.step_listener(), Err(LinkError::Ended), "nothing is read after it");
        let late = pair.listener.send(b"late", &mut pair.to_dialer);
        assert_eq!(late, Err(SendError::NotUp), "nor sent");
    }
}

#[test]
fn a_frame_of_a_wrong_length_is_refused_from_its_header() {
    let too_long = u16::try_from(MAX_RECORD_BYTES + 1).unwrap().to_be_bytes();
    let mut pair = Pair::up();
    pair.to_listener = too_long.to_vec();
    assert_eq!(pair.step_listener(), Err(LinkError::TooLarge), "a record past the limit");
    let mut pair = Pair::up();
    pair.to_listener = vec![0, 16];
    assert!(matches!(pair.step_listener(), Err(LinkError::Protocol(_))), "a record with no kind");
    for length in [47, 49] {
        let mut pair = Pair::linking(1, 2, &[1]);
        pair.to_listener = vec![0, length];
        assert!(pair.step_listener().is_err(), "a first message of {length} bytes");
    }
}

#[test]
fn a_paired_program_that_breaks_the_records_rules_is_cut_off() {
    let cases: [(&str, u8, Vec<u8>); 10] = [
        ("a second proof", 1, Vec::new()),
        ("an approval", 2, Vec::new()),
        ("an empty part", 3, Vec::new()),
        ("a short part", 3, vec![0; PART - 1]),
        ("a close that says something", 5, vec![0]),
        ("kind 0", 0, Vec::new()),
        ("a sign that says nothing", 6, Vec::new()),
        ("a sign that says more", 6, vec![0; 9]),
        ("a sign that confirms what was never given", 6, 1_u64.to_be_bytes().to_vec()),
        ("kind 7", 7, Vec::new()),
    ];
    for (name, kind, data) in cases {
        let (mut stranger, mut listener) = Stranger::up();
        let heard = listener.receive(&stranger.record(kind, &data), T0, &mut Vec::new());
        assert!(matches!(heard, Err(LinkError::Protocol(_))), "{name}: {heard:?}");
    }
    let (mut stranger, mut listener) = Stranger::linked();
    let early = listener.receive(&stranger.record(4, b"run"), T0, &mut Vec::new());
    assert!(matches!(early, Err(LinkError::Protocol(_))), "a message before the proof");

    let (mut stranger, mut listener) = Stranger::up();
    let mut endless = Ok(Vec::new());
    let mut parts = 0;
    while endless == Ok(Vec::new()) {
        endless = listener.receive(&stranger.record(3, &[0; PART]), T0, &mut Vec::new());
        parts += 1;
    }
    assert_eq!(endless, Err(LinkError::TooLarge), "a message with no end");
    assert_eq!(parts, MAX_MESSAGE_BYTES / PART + 1, "stopped at the first part past the limit");
}

#[test]
fn a_program_that_breaks_the_rules_of_pairing_is_cut_off() {
    type Records = &'static [(u8, &'static [u8])];
    let cases: [(&str, Records); 5] = [
        ("an approval that says something", &[(2, b"run")]),
        ("a second approval", &[(2, b""), (2, b"")]),
        ("a message", &[(4, b"run")]),
        ("a sign of life", &[(6, &[0; 8])]),
        ("a close that says something", &[(5, b"run")]),
    ];
    for (name, records) in cases {
        let (mut stranger, mut listener) = Stranger::pairing();
        let mut heard = Ok(Vec::new());
        for (kind, data) in records {
            assert_eq!(heard, Ok(Vec::new()), "{name}: only the last record breaks a rule");
            heard = listener.receive(&stranger.record(*kind, data), T0, &mut Vec::new());
        }
        assert!(matches!(heard, Err(LinkError::Protocol(_))), "{name}: {heard:?}");
        let approved = listener.approve(&mut Vec::new());
        assert_eq!(approved, Err(SendError::NothingToApprove), "{name}: nothing to pin");
    }
}

#[test]
fn an_ephemeral_key_serves_once() {
    let mut random = noise::Suite { ephemeral: [7; 32] }.resolve_rng().unwrap();
    let mut key = [0; 32];
    random.try_fill_bytes(&mut key).unwrap();
    assert_eq!(key, [7; 32], "the caller's key");
    assert!(random.try_fill_bytes(&mut key).is_err(), "and never again");
}

#[test]
fn a_close_is_told_apart_from_a_cut() {
    let mut pair = Pair::up();
    pair.dialer.send(b"last", &mut pair.to_listener).unwrap();
    pair.dialer.close(&mut pair.to_listener);
    let heard = pair.step_listener();
    assert_eq!(heard, Ok(vec![Event::Message(b"last".to_vec()), Event::Closed]), "closed");
    assert!(pair.dialer.ended() && pair.listener.ended(), "both ends are done");

    let (mut stranger, mut listener) = Stranger::up();
    let half = stranger.record(3, &[0; PART]);
    assert_eq!(listener.receive(&half, T0, &mut Vec::new()), Ok(Vec::new()), "half a message");
    let closed = listener.receive(&stranger.record(5, &[]), T0, &mut Vec::new());
    assert!(matches!(closed, Err(LinkError::Protocol(_))), "a close cannot cut a message short");
}

#[test]
fn silence_ends_a_handshake_and_an_approval_but_not_a_line_that_is_up() {
    let mut pair = Pair::linking(1, 2, &[1]);
    let limit = T0 + HANDSHAKE_DEADLINE;
    for line in [&mut pair.dialer, &mut pair.listener] {
        assert_eq!(line.deadline(), Some(limit), "the handshake's deadline");
        assert_eq!(
            line.tick(limit.saturating_sub(Duration::from_nanos(1))),
            Ok(()),
            "just before it"
        );
        assert_eq!(line.tick(limit), Err(LinkError::Late), "at it");
        assert!(line.ended(), "the line ends");
    }
    let mut pair = Pair::linking(1, 2, &[1]);
    let late = pair.dialer.receive(&pair.to_dialer, limit, &mut Vec::new());
    assert_eq!(late, Err(LinkError::Late), "an answer that comes too late, without a tick");

    let mut pair = Pair::pairing(code(), None, &offer(code(), None));
    pair.run().0.unwrap();
    let limit = T0 + APPROVAL_DEADLINE;
    assert_eq!(
        pair.dialer.tick(limit.saturating_sub(SECOND)),
        Ok(()),
        "people take longer than machines"
    );
    assert_eq!(pair.dialer.tick(limit), Err(LinkError::Late), "but not forever");

    // Whoever has said yes waits longer, for a yes of the last second to arrive.
    for arrives in [true, false] {
        let mut pair = Pair::pairing(code(), None, &offer(code(), None));
        pair.run().0.unwrap();
        pair.dialer.approve(&mut pair.to_listener).unwrap();
        pair.step_listener().unwrap();
        pair.listener.approve(&mut pair.to_dialer).unwrap();
        let last = limit + HANDSHAKE_DEADLINE;
        let (heard, now) = if arrives {
            (Ok(vec![Event::Paired(keys(2).public())]), last.saturating_sub(SECOND))
        } else {
            (Err(LinkError::Late), last)
        };
        assert_eq!(pair.dialer.receive(&pair.to_dialer, now, &mut Vec::new()), heard);
    }

    let mut pair = Pair::up();
    assert_eq!(pair.dialer.deadline(), None, "a line that is up has no deadline here");
    assert_eq!(pair.dialer.tick(T0 + 1_000_000 * SECOND), Ok(()), "however long it lasts");
}

#[test]
fn a_key_that_agrees_on_zero_with_everyone_cannot_link() {
    // Both of these are low-order points: every key agreement with them is all zeros.
    let mut one = [0; 32];
    one[0] = 1;
    for weak in [[0; 32], one] {
        let weak = PublicKey::from_bytes(weak);
        let (mut dialer, sent) = Line::dial_link(&keys(1), weak, fresh(11), T0);
        let (hello, _) = Hello::read(&sent).unwrap().unwrap();
        let heard = dialer.receive(&hello.answer(), T0, &mut Vec::new());
        assert_eq!(heard, Err(LinkError::Crypto), "dialing it");
        let mut listener = Line::accept_link(&keys(2), &hello, &[weak], fresh(12), T0).unwrap();
        let heard = listener.receive(&framed(&[0; 48]), T0, &mut Vec::new());
        assert_eq!(heard, Err(LinkError::NotPaired), "being dialed by it");
    }
}

#[test]
fn bytes_that_fail_leave_nothing_to_write() {
    let mut pair = Pair::linking(1, 2, &[1]);
    pair.step_dialer().unwrap();
    pair.to_listener.extend(framed(&[0; 17]));
    let mut out = b"queued".to_vec();
    let heard = pair.listener.receive(&pair.to_listener, T0, &mut out);
    assert_eq!(heard, Err(LinkError::Tampered), "a good message, then a bad record");
    assert_eq!(out, b"queued", "the caller's own bytes stay and nothing is added");
}
