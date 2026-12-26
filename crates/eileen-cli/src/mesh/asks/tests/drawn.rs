//! Draws what the agents, their computers, the person and the system's window do, in any order, and
//! checks what must hold in every one. It goes by what was shown, typed, sent and put on record, not
//! by how [`Asks`] keeps it.

use std::collections::BTreeSet;

use proptest::prelude::*;

use super::super::check::CheckOf;
use super::*;

mod step;
mod world;

use self::step::{Says, Step, WISHES, Way, step};
use self::world::{Doubt, Window, World};

impl Asks {
    /// Whether an answer of the person's went only just now, so that nobody else is asked yet.
    fn is_just_sent(&self, now: Duration) -> bool {
        self.open.iter().any(|ask| match ask.stage {
            Stage::Sent(_, next) => next.is_some_and(|next| next <= now + PATIENCE),
            Stage::New | Stage::Waits | Stage::Stands { .. } | Stage::Held(_) => false,
        })
    }
}

struct Run {
    asks: Asks,
    world: World,
}

impl Run {
    fn step(&mut self, step: Step) {
        self.turns();
        // After a sleep whatever wakes this computer comes before any timer. `off` always does, and
        // so does a no to what stands, how a check ended, and that nobody can type any more.
        let is_first = if let Step::Types(line, ago) = step {
            let at = self.world.now.saturating_sub(Duration::from_millis(ago));
            is_off(line) || self.asks.is_no_to_what_stands(line, at)
        } else {
            matches!(step, Step::Ends(_) | Step::Leaves)
        };
        if !mem::take(&mut self.world.slept) && !is_first {
            self.is_due();
        }
        let Self { asks, world } = self;
        match step {
            Step::Wants(agent, kind, waits_s) => world.wants(agent, kind, waits_s),
            Step::Closes(which) => {
                if which < world.open.len() {
                    world.open.remove(which);
                }
            }
            Step::Look => self.looks(),
            Step::Says(says) => self.says(says),
            // Beside that question it ends the mode or not, by who was stopped.
            Step::Types("ask again", _) if world.asked.is_some() => {}
            Step::Types(line, ago) if !world.nobody => {
                self.types(line, self.world.now.saturating_sub(Duration::from_millis(ago)));
            }
            Step::Types(..) => {}
            Step::Ends(answer) => self.ends(answer),
            Step::Arrives(which, way) => self.arrives(which, way),
            Step::Wait(time) => {
                let until = world.now + Duration::from_millis(time);
                while let Some(due) = self.asks.due().filter(|due| *due <= until) {
                    self.turns();
                    self.world.now = due.max(self.world.now);
                    self.is_due();
                }
                self.world.now = until.max(self.world.now);
            }
            Step::Sleeps(time) => {
                world.now += Duration::from_millis(time);
                world.slept = true;
            }
            Step::StandsStill(time) => world.stands_still = Duration::from_millis(time),
            Step::Resizes(columns) => world.columns = Some(columns),
            Step::Leaves => {
                (world.nobody, world.asked, world.hidden) = (true, None, None);
                asks.leave(world.now, world);
            }
            Step::Tears => world.torn = true,
            Step::Shows(which, shows, looks) => {
                world.known.late = shows != Shows::Yes;
                let id = world.known.on.iter().nth(which).copied();
                // What a computer says no more, or never did, stays so.
                let one = id.and_then(|id| world.known.began.get_mut(&id));
                if let Some(one) = one.filter(|one| one.shows != Shows::No) {
                    (one.shows, world.known.news) = (shows, true);
                }
                if looks {
                    self.looks();
                }
            }
            Step::Fills(full) => world.disk.full = full,
        }
        self.hears();
    }

    /// The terminal begins its next turn, once it has heard what is typed.
    fn turns(&mut self) {
        self.asks.hears();
        self.world.is_through = false;
    }

    /// A bell for nothing that is written says that something waits until somebody types. It rings
    /// once for each computer.
    fn hears(&mut self) {
        let Self { asks, world } = self;
        let waits = asks.open.iter().filter(|ask| ask.stage == Stage::Waits);
        let waits = waits.map(|ask| ask.request.machine.clone());
        let (rest, others): (BTreeSet<_>, BTreeSet<_>) =
            waits.partition(|machine| world.rests(machine));
        let stands = world.stands.is_some() || world.asked.is_some();
        if mem::take(&mut world.rang) {
            assert!(!rest.is_subset(&world.rung), "it rings for nothing");
            world.rung.extend(rest);
        } else if !stands && others.is_empty() && !asks.is_just_sent(world.now) {
            assert!(rest.is_subset(&world.rung), "nobody hears that something waits");
        }
    }

    /// The system says whether it can ask the person, if it was asked.
    fn says(&mut self, says: Says) {
        let Self { asks, world } = self;
        if mem::take(&mut world.looks) {
            world.cannot = says == Says::No;
            let (what, reason) = ("the check of the person", "no password is set");
            let says = match says {
                Says::Yes => Ok(()),
                Says::No => Err(PlatformError::Refused { what, reason }),
                Says::Nothing => Err(PlatformError::DeadlineExceeded { call: what }),
            };
            asks.can_ask(&says, world.now, world);
            world.cannot = false;
        }
    }

    /// The person typed this `at` that time. What it is for is known by what they could read.
    fn types(&mut self, line: &'static str, at: Duration) {
        let Self { asks, world } = self;
        world.typed = Some((line, at));
        world.quiet.clear();
        world.left.clear();
        world.rung.clear();
        let is_of_mode = world.asked.is_some() || WISHES.contains(&line);
        if (line.starts_with("no") || is_off(line)) && world.asked.is_some() {
            (world.refused, world.asked) = (Some(world.now), None);
        }
        if is_off(line) || asks.means_off(line) {
            let open = asks.open.iter().map(|ask| ask.request.number).collect();
            let may_run = world.may_run(&open);
            world.hidden = world.hidden.filter(|_| world.asked.is_some());
            world.named.clear();
            asks.off(world.now, world);
            assert!(world.known.on.is_empty(), "it goes on after `off`");
            assert!(world.torn || world.names(&may_run), "not named: {may_run:?}");
            self.is_due();
            self.looks();
        } else if is_of_mode {
            asks.typed(line, at, world.now, world);
            if world.asked.is_none() {
                // What the question hid may have left as this was heard.
                self.notices();
                self.world.hidden = None;
            }
        } else {
            self.answers(line, at);
        }
        self.world.typed = None;
    }

    /// The same of a line that is not about the bypass mode.
    fn answers(&mut self, line: &'static str, at: Duration) {
        let Self { asks, world } = self;
        let is_answer = ["yes", "always", "no"].iter().any(|word| line.starts_with(word));
        let is_read = world.stands.filter(|number| world.typed_for(*number).is_some());
        let is_open = world.window.is_some_and(|window| !window.back);
        // It may be for something that is gone, and so for none, even if nobody could read this one
        // yet.
        let doubt = if is_answer { mem::take(&mut world.gone) } else { Doubt::No };
        world.in_doubt = doubt;
        let is_shown_again = if doubt == Doubt::Yes {
            world.typed = None;
            world.stands
        } else {
            is_read.filter(|_| line.starts_with("yes,"))
        };
        if let Some(number) = is_shown_again.filter(|_| !is_open) {
            world.again.insert(number);
            world.stands = None;
        }
        let has_room = world.window.is_none() && !world.torn;
        let stands_still = !world.stands_still.is_zero();
        asks.typed(line, at, world.now, world);
        (world.typed, world.in_doubt) = (None, Doubt::No);
        if is_answer {
            // What the mode let through as this was heard has left by now, and this was for that.
            // Another one may leave after that, where the terminal stands still as it answers.
            world.gone = if stands_still { world.gone.min(Doubt::Maybe) } else { Doubt::No };
        }
        // Where the mode has to let it through, that may be over by now.
        let is_sure = |number: &u64| {
            is_shown_again.is_none()
                && doubt == Doubt::No
                && !world.needs(*number, WantNeed::Bypass)
        };
        let Some(number) = is_read.filter(is_sure) else { return };
        let is_always = line == "always" && world.all[&number].want.covers == WantCovers::SameCall;
        // The mode may let it through before that yes is heard, and it never goes before a no.
        let is_covered = world.goes_through(number);
        if has_room && (line == "yes" || is_always) && !is_covered {
            let of = world.window.and_then(|window| window.of).map(|(number, _)| number);
            assert_eq!(of, Some(number), "{line} is lost");
        }
        if line.starts_with("no") {
            let is_no = |answer: &Answer| matches!(answer, Answer::No(_));
            let mut flight = world.flight.iter();
            let is_sent = flight.any(|(one, answer)| one.number == number && is_no(answer));
            assert!(is_sent, "a no to {number} is lost");
        }
    }

    /// The system's window has gone with this answer.
    fn ends(&mut self, answer: CheckAnswer) {
        let Self { asks, world } = self;
        let Some(window) = world.window.take() else { return };
        world.ended = (!window.back).then_some((window, answer));
        if window.of.is_none() && !window.back {
            let (question, _) = world.asked.take().expect("no question stands");
            world.hidden = None;
            match answer {
                CheckAnswer::Allowed => world.passed = Some(question),
                CheckAnswer::Denied => world.refused = Some(world.now),
                CheckAnswer::NotRecognized | CheckAnswer::Closed | CheckAnswer::Busy => {
                    world.gone = Doubt::Yes;
                }
            }
        }
        if let Some((number, _)) = window.of.filter(|_| !window.back)
            && answer == CheckAnswer::Allowed
        {
            world.forgets_noes(number);
        }
        asks.checked(Ok(answer), world.now, world);
        (world.passed, world.ended) = (None, None);
    }

    fn looks(&mut self) {
        self.world.sees();
        self.asks.look(self.world.open.clone(), self.world.now, &mut self.world);
        self.world.known.news = false;
    }

    /// Whatever is due comes before the next step, as it does in the terminal.
    fn is_due(&mut self) {
        if self.asks.due().is_some_and(|due| due <= self.world.now) {
            self.world.is_late();
            self.asks.tick(self.world.now, &mut self.world);
        }
        self.hears();
    }

    fn arrives(&mut self, which: usize, way: Way) {
        let Self { asks, world } = self;
        if which >= world.flight.len() {
            return;
        }
        let (request, answer) = world.flight.remove(which);
        let number = request.number;
        let went = match way {
            Way::Fails => Err(away()),
            Way::IsLost(_) => Err(MeshError::NoAnswer),
            Way::IsLate => Err(refused(NOT_OPEN)),
            Way::NotShown if !answer.is_no() => {
                world.unshown.insert(number);
                Err(refused(NOT_SHOWN))
            }
            Way::NoMode if world.goes_by_the_mode(number, &answer) => Err(refused(NO_MODE)),
            Way::GetsThere | Way::NotShown | Way::NoMode => Ok(()),
        };
        if matches!(way, Way::IsLost(_)) {
            world.loses(number, &answer);
        }
        let said = answer.said();
        if went.is_err() {
            world.again.insert(number);
            match said {
                Some(Said::No) => world.lost_noes.insert(number),
                Some(Said::Yes(_)) => world.lost_noes.remove(&number),
                None => false,
            };
        }
        if let (Some(said), Way::IsLost(_)) = (said, way) {
            let lost = world.lost.entry(number).or_insert(said);
            *lost = said.max(*lost);
        }
        if went.is_ok() {
            // It was still open, so none before this one got there.
            world.lost.remove(&number);
        }
        // Whatever else is over stays open until the news of it comes.
        if way == Way::IsLost(true) {
            world.open.retain(|open| open.number != number);
        }
        asks.settled(&Key::of(&request), went, world.now, world);
    }

    /// Whoever sees that a request is not asked about any more could not have read it.
    fn notices(&mut self) {
        let Self { asks, world } = self;
        // They left the screen for as long as it seems that the mode lets them through.
        let news = asks.open.iter().filter(|ask| ask.stage == Stage::New);
        let news: BTreeSet<_> = news.map(|ask| ask.key.number).collect();
        if world.stands.or(world.hidden).is_some_and(|number| news.contains(&number)) {
            world.may_lose_it();
        }
        world.again.extend(news);
    }

    /// What holds between any two steps.
    fn check(&self) {
        let Self { asks, world } = self;
        let standing: Vec<_> = asks.open.iter().filter(|ask| ask.stands()).collect();
        assert!(standing.len() <= 1, "two requests stand");
        let standing = standing.first().map(|ask| ask.request.number);
        assert_eq!(standing, world.stands, "what stands is what was shown last");
        let sent = asks.open.iter().filter(|ask| matches!(ask.stage, Stage::Sent(..)));
        let sent: BTreeSet<_> = sent.map(|ask| ask.request.number).collect();
        let flight: BTreeSet<_> = world.flight.iter().map(|(one, _)| one.number).collect();
        assert_eq!(sent, flight, "each answer on its way is of a request that waits for it");
        let window = asks.check.as_ref().map(|check| Window {
            of: match &check.of {
                CheckOf::Request(key, yes) => Some((key.number, *yes)),
                CheckOf::Mode => None,
            },
            back: check.back,
        });
        assert_eq!(window, world.window);
        assert_eq!(asks.mode.is_asked(), world.asked.is_some(), "the same question stands");
        assert!(world.asked.is_none() || standing.is_none(), "a request stands beside it");
        if let Some(window) = window.filter(|window| !window.back) {
            let number = window.of.map(|(number, _)| number);
            assert_eq!(standing, number, "a check is open for what stands");
        }
        let is_on = !asks.on(world.now).is_empty();
        assert_eq!(is_on, !world.known.on.is_empty(), "the title says what the computers know");
        // Nothing waits for its turn but behind another one of the person's, whose answer went only
        // just now if it was given, for a wider window, or for somebody who is there.
        let waits = |ask: &Ask| ask.stage == Stage::Waits && !world.rests(&ask.request.machine);
        let waits = asks.open.iter().any(waits);
        let just_sent = asks.is_just_sent(world.now);
        let is_held = standing.is_some() || world.asked.is_some() || just_sent || asks.narrow;
        assert!(!waits || is_held, "nobody is asked");
        // What just came waits to hear from the system. One that the person need not be asked about
        // waits for its computer alone, or for its turn, which comes at once.
        let is_next = asks.due().is_some_and(|due| due <= world.now);
        let is_late = |id: &BypassId| world.known.began[id].shows == Shows::NotYet;
        let is_waited_for =
            world.looks || world.known.news || world.known.on.iter().any(is_late) || is_next;
        let is_new = asks.open.iter().any(|ask| ask.stage == Stage::New);
        assert!(!is_new || is_waited_for, "something waits for nothing");
        let rests = asks.open.iter().any(|ask| !matches!(ask.stage, Stage::Sent(_, None)));
        // The question waits for the end of its check, or of the one before.
        let opens = world.asked.is_some() && window.is_none();
        let is_due = rests || opens || is_on;
        assert_eq!(asks.due().is_some(), is_due, "whatever waits has an end");
    }

    /// Nobody does anything more, and every answer gets there.
    fn rest(&mut self) {
        self.world.columns = None;
        self.step(Step::Look);
        self.step(Step::Types("off", 0));
        // Each turn ends a request, a window or an answer's way.
        for _ in 0..3 * self.world.all.len() + 3 {
            self.step(Step::Ends(CheckAnswer::Closed));
            self.step(Step::Arrives(0, Way::GetsThere));
            self.step(Step::Wait(600_000));
            self.notices();
            self.check();
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1_000))]

    #[test]
    fn whatever_happens_only_the_person_says_yes_and_every_request_ends(
        // Now and then somebody types next to nothing for a long time.
        steps in prop_oneof![3 => Just(18), 1 => Just(1)]
            .prop_flat_map(|types| prop::collection::vec(step(types), 0..200)),
    ) {
        let mut run = Run { asks: Asks::default(), world: World::default() };
        for step in steps {
            run.step(step);
            run.notices();
            run.check();
        }
        run.rest();
        prop_assert!(run.asks.open.is_empty(), "left over: {:?}", run.asks.open);
        prop_assert!(run.world.window.is_none() && run.world.flight.is_empty());
        // Whatever may have counted unheard was told of in the end.
        let unheard = run.world.unheard();
        prop_assert!(unheard.is_empty() || run.world.torn, "{unheard:?}");
    }
}
