//! Many pairings, each drawn from one seed. The network does something to one message, or breaks at
//! some moment. People think for long, say no or give up, and a newer code is shown. Others come
//! too, with the code or without. Time is paused, so a run of minutes takes milliseconds. A failure
//! names its seed; put it in `SEEDS`' place to run it alone.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::{Arc, Mutex};

use eileen_stdx::rng::CoreRng;
use tokio::io::AsyncWriteExt as _;

use super::super::world::{Fault, Strike};
use super::*;
use crate::link::PublicKey;

const SEEDS: Range<u64> = 0..200;
/// Where the computer that joins dials the home. Nobody else does.
const MIDDLE: &str = "middle:1";
/// The numbers of the computers.
const HOMES: u8 = 1;
const NODES: u8 = 2;
const THIEFS: u8 = 3;
const GUESSERS: u8 = 4;

const fn ms(time: u64) -> Duration {
    Duration::from_millis(time)
}

/// What a person does who is asked.
#[derive(Debug, Clone, Copy)]
struct Person {
    thinks: Duration,
    says_yes: bool,
}

#[derive(Debug)]
struct Plan {
    /// How long bytes take each way.
    delay: Duration,
    /// What comes to which message.
    strike: Option<(usize, Fault)>,
    /// When the line breaks, and how.
    breaks: Option<(Duration, Line)>,
    /// When a second code is shown, and whether the first question stays open.
    second: Option<(Duration, bool)>,
    /// When a code is typed on the other computer, and whether it is the first one in any case.
    joins: Duration,
    older: bool,
    /// How much later the question is closed there, whatever was said.
    gives_up: Option<Duration>,
    home: Person,
    node: Person,
    /// Whether the home looks at the connection while its person thinks.
    watched: bool,
    /// Whether that person says the same to whoever comes.
    careless: bool,
    /// When somebody joins who saw the newest code.
    thief: Option<Duration>,
    /// When somebody tries any code, and when somebody asks to pair and says no more.
    guesses: Vec<Duration>,
    silent: Vec<Duration>,
}

impl Plan {
    fn draw(seed: u64) -> Self {
        let draw = &mut CoreRng::from_seed(seed);
        // Six messages prove the code, and the others are the two answers and the goodbyes.
        let one = |draw: &mut CoreRng| {
            let one = if draw.chance(1, 2) { draw.range(6, 10) } else { draw.below(10) };
            usize::try_from(one).unwrap()
        };
        let any = |draw: &mut CoreRng| {
            let within = if draw.chance(1, 2) { 8000 } else { 130_000 };
            ms(draw.below(within))
        };
        let person = |draw: &mut CoreRng| Person {
            thinks: ms(match draw.below(6) {
                0..=2 => draw.below(500),
                3 | 4 => draw.below(10_000),
                _ => 100_000 + draw.below(25_000),
            }),
            says_yes: draw.chance(19, 20),
        };
        let times = |draw: &mut CoreRng| {
            let times = 0..draw.below(4);
            times.map(|_| ms(draw.below(5000))).collect()
        };
        let delay = [0, 3, 40, 400][usize::try_from(draw.below(4)).unwrap()];
        let (mut strike, mut breaks) = (None, None);
        match draw.below(12) {
            0..=2 => {}
            3 => breaks = Some((any(draw), Line::Cut)),
            4 => breaks = Some((any(draw), Line::Held)),
            5 => strike = Some((one(draw), Fault::Cut)),
            6 => strike = Some((one(draw), Fault::CutAfter)),
            7 => strike = Some((one(draw), Fault::Silence)),
            8 | 9 => strike = Some((one(draw), Fault::Late(any(draw)))),
            10 => strike = Some((one(draw), Fault::Damage)),
            _ => strike = Some((one(draw), Fault::Twice)),
        }
        let joins = if draw.chance(1, 10) { 57_000 + draw.below(6000) } else { draw.below(3000) };
        let second = draw.chance(1, 2).then(|| {
            // Mostly before the first code is typed, or while the two computers meet.
            let meets = joins + draw.below(8 * delay + 5);
            let at = if draw.chance(1, 2) { meets } else { draw.below(4000) };
            (ms(at), draw.chance(1, 2))
        });
        Self {
            delay: ms(delay),
            strike,
            breaks,
            second,
            joins: ms(joins),
            older: draw.chance(1, 4),
            gives_up: draw.chance(1, 5).then(|| any(draw)),
            home: person(draw),
            node: person(draw),
            watched: draw.chance(1, 2),
            careless: draw.chance(1, 3),
            thief: draw.chance(1, 4).then(|| ms(draw.below(6000))),
            guesses: times(draw),
            silent: times(draw),
        }
    }
}

/// One run, and what is written down of it.
struct Run {
    plan: Plan,
    wires: Wires,
    strike: Option<Arc<Strike>>,
    began: Instant,
    home: Computer,
    node: Computer,
    thief: Computer,
    guesser: Computer,
    /// The codes that were shown, and when.
    codes: Mutex<Vec<(PairingCode, Duration)>>,
    /// Which of them was typed on the computer that joins.
    typed: Mutex<Option<usize>>,
    /// Who came with which of the codes, and when.
    came: Mutex<BTreeMap<PublicKey, (usize, Duration)>>,
    /// Whose person said yes to whom in time, and when.
    yes: Mutex<BTreeMap<(u8, PublicKey), Duration>>,
}

impl Run {
    fn new(seed: u64) -> Self {
        let (plan, wires) = (Plan::draw(seed), Wires::default());
        let home = Computer::start(parts(roster(HOMES), &wires, HOMES), Some(wires.listen(HOME).1));
        wires.also(MIDDLE, HOME);
        wires.delay(HOME, plan.delay);
        wires.delay(MIDDLE, plan.delay);
        let strike = plan.strike.map(|(before, fault)| wires.strike(MIDDLE, before, fault));
        let [node, thief, guesser] = [NODES, THIEFS, GUESSERS]
            .map(|seed| Computer::start(parts(roster(seed), &wires, seed), None));
        let (codes, typed) = (Mutex::default(), Mutex::default());
        let (came, yes) = (Mutex::default(), Mutex::default());
        let began = Instant::now();
        Self { plan, wires, strike, began, home, node, thief, guesser, codes, typed, came, yes }
    }

    fn now(&self) -> Duration {
        self.began.elapsed()
    }

    /// The person of the computer `asks` thinks about whether to pair with the one that was `met`.
    async fn asked(&self, asks: u8, person: Person, met: Candidate) -> Option<String> {
        assert_eq!(met.comparison(), Comparison::of(key(asks), met.key()), "what is shown");
        let asked = Instant::now();
        sleep(person.thinks).await;
        if person.says_yes && asked.elapsed() < APPROVAL_DEADLINE {
            self.yes.lock().unwrap().insert((asks, met.key()), self.now());
        }
        person.says_yes.then(|| "other".to_owned())
    }

    /// The home shows a code, and its person answers whoever comes with it.
    async fn shows(&self) -> Option<Settled> {
        let invite = self.home.node.invite(None).unwrap();
        let number = {
            let mut codes = self.codes.lock().unwrap();
            codes.push((invite.code().clone(), self.now()));
            codes.len() - 1
        };
        let guest = invite.guest().await?;
        let met = guest.candidate();
        self.came.lock().unwrap().insert(met.key(), (number, self.now()));
        let says_yes = self.plan.home.says_yes && (self.plan.careless || met.key() == key(NODES));
        let answer = self.asked(HOMES, Person { says_yes, ..self.plan.home }, met);
        Some(if self.plan.watched {
            guest.settle(answer).await
        } else {
            let answer = answer.await;
            guest.settle(ready(answer)).await
        })
    }

    /// How the pairings ended at the home whose questions stayed open.
    async fn homes(&self) -> Vec<Settled> {
        let Some((at, stays)) = self.plan.second else {
            return self.shows().await.into_iter().collect();
        };
        let first = async {
            if stays { self.shows().await } else { timeout(at, self.shows()).await.ok()? }
        };
        let second = async {
            sleep(at).await;
            self.shows().await
        };
        let (first, second) = tokio::join!(first, second);
        [first, second].into_iter().flatten().collect()
    }

    /// How the pairing ended at the other computer. `None` if its question was closed.
    async fn joins(&self) -> Option<Settled> {
        sleep(self.plan.joins).await;
        let code = {
            let codes = self.codes.lock().unwrap();
            let number = if self.plan.older { 0 } else { codes.len() - 1 };
            *self.typed.lock().unwrap() = Some(number);
            codes[number].0.clone()
        };
        let asks = |met| self.asked(NODES, self.plan.node, met);
        let joins = self.node.node.join(MIDDLE, &code, None, asks);
        match self.plan.gives_up {
            Some(after) => timeout(after, joins).await.ok(),
            None => Some(joins.await),
        }
    }

    async fn steals(&self) {
        let Some(at) = self.plan.thief else { return };
        sleep(at).await;
        let code = self.codes.lock().unwrap().last().unwrap().0.clone();
        let at_once = Person { thinks: Duration::ZERO, says_yes: true };
        let asks = |met| self.asked(THIEFS, at_once, met);
        drop(self.thief.node.join(HOME, &code, None, asks).await);
    }

    async fn guesses(&self) {
        for (number, at) in (0..).zip(&self.plan.guesses) {
            tokio::time::sleep_until(self.began + *at).await;
            let wrong = PairingCode::from_random([number; 20]);
            failed(&self.guesser.node.join(HOME, &wrong, None, unasked).await);
        }
    }

    async fn breaks(&self) {
        let Some((at, line)) = self.plan.breaks else { return };
        sleep(at).await;
        if self.wires.opened(MIDDLE) > 0 {
            self.wires.all(MIDDLE, line);
        }
    }

    /// How it ended at the home, and at the computer that joins.
    async fn runs(&self) -> (Vec<Settled>, Option<Settled>) {
        let silent = async {
            let mut open = Vec::new();
            for at in &self.plan.silent {
                tokio::time::sleep_until(self.began + *at).await;
                let mut stream = self.wires.open(HOME, [10, 0, 0, 99].into()).await.unwrap();
                stream.write_all(b"EILEEN\x03\x01\x01\x01").await.unwrap();
                open.push(stream);
            }
            open
        };
        let all = async {
            let pairs = async { tokio::join!(self.homes(), self.joins()) };
            tokio::join!(pairs, self.steals(), self.guesses(), self.breaks(), silent).0
        };
        let ended = timeout(400 * SECOND, all).await.expect("somebody waits for ever");
        // A pairing goes on after its question was closed, and whoever is paired connects.
        sleep(2 * HANDSHAKE_DEADLINE).await;
        ended
    }

    /// Whether something came between the two at the moment of the last yes, `at`. Then one of them
    /// may count the other as paired alone.
    fn is_torn(&self, at: Duration) -> bool {
        let struck = self.strike.as_ref().and_then(|strike| strike.when());
        let struck = struck.map(|when| {
            let when = when - self.began;
            let Some((_, Fault::Late(time))) = self.plan.strike else { return (when, when) };
            (when, when + time)
        });
        let broke = self.plan.breaks.map(|(at, _)| (at, at));
        let closed = self.plan.gives_up.map(|after| self.plan.joins + after);
        let dropped = self.plan.second.filter(|(_, stays)| !stays).map(|(at, _)| at);
        let whens = [struck, broke, closed.zip(closed), dropped.zip(dropped)];
        // A computer that left may not be missed yet, and the goodbye that tells that the yes was
        // heard has to come back. Whatever is sent in a row arrives one after the other.
        let (before, after) = (2 * self.plan.delay + ms(1), 4 * self.plan.delay + ms(1));
        let (from, until) = (at.saturating_sub(before), at + after);
        whens.into_iter().flatten().any(|(began, ended)| began <= until && ended >= from)
    }

    /// Whether nothing comes between the two.
    fn is_calm(&self) -> bool {
        let Plan { strike, breaks, second, gives_up, .. } = &self.plan;
        let stays = second.is_none_or(|(_, stays)| stays);
        strike.is_none() && breaks.is_none() && gives_up.is_none() && stays
    }

    /// Whether the code that was typed is still the one on show when it is asked for and when it is
    /// proved. `None` if that happens at the same moment.
    fn is_good(&self) -> Option<bool> {
        let (codes, typed) = (self.codes.lock().unwrap().clone(), *self.typed.lock().unwrap());
        let typed = typed.unwrap();
        let (asked, over) = (self.plan.joins + self.plan.delay, codes[typed].1 + CODE_LIFETIME);
        // The first message asks for it, and the fifth one proves it.
        let proved = self.plan.joins + 5 * self.plan.delay;
        let next = codes.get(typed + 1).map_or(Duration::MAX, |(_, shown)| *shown);
        (asked != over && proved != next).then_some(asked < over && proved < next)
    }

    /// Whether the computer `holder` has `other` paired. What it stored must say the same.
    fn holds(&self, holder: u8, other: u8) -> bool {
        let computer = match holder {
            HOMES => &self.home,
            NODES => &self.node,
            _ => &self.thief,
        };
        let paired: Vec<_> = computer.node.paired().into_iter().map(|(paired, _)| paired).collect();
        let stored = computer.disk.stored.lock().unwrap().last().cloned();
        let stored = stored.map(|stored| Roster::read(&stored).unwrap());
        assert_eq!(stored.map_or_else(Vec::new, |roster| roster.paired().to_vec()), paired);
        let Some(other) = paired.iter().find(|one| one.key() == Some(key(other))) else {
            return false;
        };
        assert_eq!(other.home(), holder != HOMES, "who gives the orders");
        true
    }
}

async fn check(seed: u64, kinds: &mut BTreeMap<&'static str, usize>) {
    let run = Run::new(seed);
    let (settled, joined) = run.runs().await;
    let (yes, came) = (run.yes.lock().unwrap().clone(), run.came.lock().unwrap().clone());
    let what = format!("seed {seed}: {:?} {settled:?} {joined:?} {came:?} {yes:?}", run.plan);

    let both_said_yes = |other| {
        let (here, there) = (yes.get(&(HOMES, key(other))), yes.get(&(other, key(HOMES))));
        here.zip(there).map(|(here, there)| *here.max(there))
    };
    for other in [NODES, THIEFS] {
        let paired = run.holds(HOMES, other) || run.holds(other, HOMES);
        assert!(!paired || both_said_yes(other).is_some(), "somebody was not asked: {what}");
    }
    assert!(run.guesser.node.paired().is_empty(), "somebody guessed: {what}");
    let (worker, desk) = (run.holds(HOMES, NODES), run.holds(NODES, HOMES));
    let held = usize::from(worker) + usize::from(run.holds(HOMES, THIEFS));
    assert_eq!(run.home.node.paired().len(), held, "{what}");

    // Each person is told what is true.
    assert!(joined.is_none_or(|joined| joined.is_ok() == desk), "{what}");
    let told = settled.iter().filter(|settled| settled.is_ok()).count();
    let all = run.plan.second.is_none_or(|(_, stays)| stays);
    assert!(told == held || (told < held && !all), "{what}");

    // A code lets in one computer at most, and nobody once there is a newer one.
    let typed = *run.typed.lock().unwrap();
    let node = came.get(&key(NODES));
    assert!(node.is_none_or(|(number, _)| Some(*number) == typed), "{what}");
    for (number, at) in came.values() {
        let newer = run.codes.lock().unwrap().get(number + 1).map(|(_, shown)| *shown);
        assert!(newer.is_none_or(|newer| *at <= newer), "the old code was good: {what}");
    }

    let last = both_said_yes(NODES);
    if run.is_calm() {
        assert_eq!((worker, desk), (last.is_some(), last.is_some()), "{what}");
        let good = run.is_good().filter(|_| run.plan.thief.is_none());
        assert!(good.is_none_or(|good| good == node.is_some()), "{good:?} {what}");
    }
    let torn = last.is_some_and(|last| run.is_torn(last));
    assert!(worker == desk || torn, "one is paired alone, and nothing came between them: {what}");
    let kind = match (worker, desk) {
        (true, true) => "both",
        (true, false) => "the home alone",
        (false, true) => "the other alone",
        (false, false) => "neither",
    };
    *kinds.entry(kind).or_default() += 1;
    if run.holds(THIEFS, HOMES) {
        *kinds.entry("a thief, by a careless yes").or_default() += 1;
    }

    // Pairing again puts it right.
    let (worker, desk) = pair(&run.home, &run.node, MIDDLE).await;
    assert!(worker.is_ok() && desk.is_ok(), "{worker:?} {desk:?} {what}");
    let again = Instant::now();
    while list(&run.home, NODES).await.is_err() {
        assert!(again.elapsed() < 2 * SECOND + 12 * run.plan.delay, "they do not talk: {what}");
        sleep(ms(10)).await;
    }
}

#[tokio::test(start_paused = true)]
async fn only_computers_whose_people_both_said_yes_are_ever_paired() {
    let mut kinds = BTreeMap::new();
    for seed in SEEDS {
        Box::pin(check(seed, &mut kinds)).await;
    }
    println!("{kinds:?}");
    assert_eq!(kinds.len(), 5, "not every kind of run happened: {kinds:?}");
}
