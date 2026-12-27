//! Lets an agent, its session and its home take the drawn steps, and checks what holds between any
//! two of them.

use super::*;

/// An agent among them.
pub(super) struct Run {
    pub(super) agent: Agent,
    pub(super) world: World,
    now: Duration,
}

impl Run {
    pub(super) fn new(mut world: World) -> Self {
        let task = "the task".to_owned();
        let start = StartAgent {
            agent: AGENT,
            route: Route::CLAUDE,
            label: "fixer".to_owned(),
            folder: String::new(),
            model: None,
            task: task.clone(),
        };
        world.order(name::START, to_value(start).unwrap());
        world.messages.push(task.clone());
        let place = Place { reads_as_judged: !world.old, ..place() };
        let begin = Begin { place, task, ..begin() };
        let agent = Agent::begin(begin, &mut world);
        Self { agent, world, now: Duration::ZERO }
    }

    fn heard(&mut self, heard: Heard) {
        self.agent.heard(heard, self.now, &mut self.world);
    }

    pub(super) fn step(&mut self, step: Step) {
        match step {
            Step::Go => self.world.go(),
            Step::Write => self.world.uses("Write", None),
            Step::Run(which) => self.world.uses("Bash", LINES.get(which).copied()),
            Step::Ask => self.world.uses(ASK_USER_THERE, None),
            Step::Look => self.world.uses(LOOK, None),
            Step::Unasked => self.world.runs_unasked(),
            Step::Forge => self.world.forge(),
            Step::GiveUp(which) => {
                let number = self.world.uses.keys().cycle().nth(which).copied();
                if let Some(number) = number {
                    self.world.result(number, false);
                }
            }
            Step::Done => self.world.done(),
            Step::Fail => self.world.fail(false),
            Step::SignedOut => self.world.fail(true),
            Step::Stray => self.stray(),
            Step::Crash => {
                self.world.broke = true;
                self.world.exit(Some(1));
            }
            Step::Read => self.read(),
            Step::Arrive => self.arrive(),
            Step::Tell => {
                let number = self.world.new_number();
                let input = AgentInputId::from_parts(1, number.into());
                let text = format!("message {number};");
                let tell = TellAgent { agent: AGENT, input, text: text.clone() };
                if self.world.order(name::TELL, to_value(tell).unwrap()) {
                    self.world.messages.push(text);
                }
            }
            Step::Answer(which) => {
                let Some(question) = self.world.open.iter().cycle().nth(which).copied() else {
                    return;
                };
                let text = format!("answer {};", self.world.new_number());
                let answers = vec![text.clone()];
                let answer = AnswerAgent { agent: AGENT, question, answers };
                let answer = to_value(answer).unwrap();
                assert!(self.world.order(name::ANSWER, answer), "it was open");
                self.world.answers.insert(text, self.world.questions[&question]);
            }
            Step::Permit(which, answer, by) => self.permit(which, answer, by),
            Step::Interrupt => {
                let input = AgentInputId::from_parts(1, self.world.new_number().into());
                let interrupt = InterruptAgent { agent: AGENT, input };
                self.world.order(name::INTERRUPT, to_value(interrupt).unwrap());
            }
            Step::Mode => self.world.mode = self.world.knows_mode && !self.world.mode,
            // The host says this first, whatever else waits.
            Step::Hear if self.world.mode != self.world.heard_mode => {
                let covered = self.world.covered();
                self.agent.told(Told::Mode(covered), self.now, &mut self.world);
            }
            Step::Hear => {
                if let Some(told) = self.world.orders.pop_front() {
                    let stops = matches!(told, Told::Interrupt) && self.agent.turn.is_some();
                    self.world.told_to_stop |= stops;
                    self.agent.told(told, self.now, &mut self.world);
                }
            }
            Step::Wait(seconds) => self.wait(Duration::from_secs(seconds.into())),
            Step::End => {
                self.world.stopped = true;
                self.agent.end(AgentEnd::Stopped, self.now, &mut self.world);
            }
        }
    }

    /// The home answers one of the open requests, with what it can say to that one.
    fn permit(&mut self, which: usize, answer: PermitAnswer, by: PermitBy) {
        let Some((request, (want, number))) = self.world.wants.iter().cycle().nth(which) else {
            return;
        };
        let (request, number) = (*request, *number);
        let by = if want.needs.contains(&WantNeed::Bypass) { PermitBy::Bypass } else { by };
        if by == PermitBy::Bypass && self.world.mode && answer != PermitAnswer::Deny {
            // Nothing shows the mode to this book, so it takes no yes by it.
            let event = AgentEvent::Permitted { request, how: PermitEnd::Allowed };
            let news = self.world.book.record(AGENT, event, WallTime(0));
            self.world.see(&news);
            self.world.allowed.insert(number);
            let allowed = Some(WantCovers::ThisCall);
            self.world.orders.push_back(Told::Permit { request, allowed, by, words: None });
            return;
        }
        let may_last = want.covers == WantCovers::SameCall && by == PermitBy::Person;
        let lasts = answer == PermitAnswer::AllowSame;
        let answer = if lasts && !may_last { PermitAnswer::AllowOnce } else { answer };
        let shown = digest(want).unwrap();
        let permit = PermitAgent { agent: AGENT, request, shown, answer, by, words: None };
        let counts = answer == PermitAnswer::Deny || by != PermitBy::Bypass;
        let ordered = self.world.order(name::PERMIT, to_value(permit).unwrap());
        assert_eq!(ordered, counts, "it was open, and nobody can say yes by a mode that is off");
        if !counts {
            return;
        }
        if answer != PermitAnswer::Deny {
            self.world.allowed.insert(number);
        }
        if answer == PermitAnswer::AllowSame {
            self.world.lasting.insert(number);
        }
    }

    fn read(&mut self) {
        if let Some(event) = self.world.written.pop_front() {
            self.world.seen |= matches!(event, WorkerEvent::Init { .. });
            let unasked = if let WorkerEvent::ToolResult { tool_use_id, .. } = &event {
                self.world.settled.insert(tool_use_id.clone());
                self.world.unasked.contains(tool_use_id)
            } else {
                false
            };
            self.heard(Heard::Did(event));
            let ends = self.agent.ending.is_some() || self.is_over();
            assert!(ends || !unasked, "a tool ran unasked, and the agent works on");
        }
    }

    fn arrive(&mut self) {
        if let Some(heard) = self.world.flight.pop_front() {
            match &heard {
                Heard::Call(id, _) => self.world.taking = self.world.calls.get(id).copied(),
                Heard::Hook(HookRequest::PreToolUse { request, .. }) => {
                    self.world.judged.insert(*request, self.world.has_read);
                }
                Heard::Hook(_) | Heard::Did(_) => {}
            }
            self.heard(heard);
            if let Some(number) = self.world.taking.take()
                && self.world.ran.contains_key(&number)
            {
                let asked = self.world.wanted.contains(&number) || self.agent.ending.is_some();
                assert!(asked || !self.world.waits_for(number), "nobody asked for use {number}");
            }
        }
    }

    /// The agent reads it while it is idle. In a turn it could not tell it from the turn's own.
    fn stray(&mut self) {
        let world = &self.world;
        let at_rest = world.lines.is_empty() && world.written.is_empty() && !world.in_turn;
        if at_rest && world.shown && !world.gone {
            self.heard(Heard::Did(done(false, "Nobody asked for this.")));
        }
    }

    fn wait(&mut self, time: Duration) {
        let until = self.now + time;
        while let Some(due) = self.agent.due().filter(|due| *due <= until) {
            if self.agent.init_by() == Some(due) && self.world.has_more() {
                // The agent would have read that long before.
                self.world.go();
                self.read();
                continue;
            }
            self.now = due;
            self.agent.tick(due, &mut self.world);
            self.heed();
            if self.is_over() {
                return;
            }
            assert!(self.agent.due().is_none_or(|next| next > due), "it would never come to rest");
        }
        self.now = until;
    }

    /// Before the next interrupt is due, the session has long begun with the message it is for, or
    /// done what the last one said.
    fn heed(&mut self) {
        if self.agent.interrupted().is_some() {
            self.world.go();
            if self.world.interrupted {
                self.world.done();
            }
            while !self.world.written.is_empty() {
                self.read();
            }
        }
    }

    pub(super) const fn is_over(&self) -> bool {
        self.agent.over().is_some()
    }

    /// The session does all that it has to, and nobody asks or says anything more.
    pub(super) fn rest(&mut self) {
        let steps =
            [Step::Hear, Step::Go, Step::Arrive, Step::Read, Step::Wait(50_000), Step::Done];
        for step in steps.into_iter().cycle().take(3000) {
            let has_heard = self.world.mode == self.world.heard_mode;
            let idle = self.agent.turn.is_none() && self.world.orders.is_empty() && has_heard;
            let rests = self.is_over() || (idle && self.agent.ending.is_none() && !self.world.gone);
            if rests && self.world.flight.is_empty() {
                break;
            }
            self.step(step);
            self.check();
        }
    }

    /// What holds between any two steps.
    pub(super) fn check(&mut self) {
        let withdrawn = mem::take(&mut self.world.withdrawn);
        // One that ends is the host's to record.
        if self.agent.ending.is_some() || self.is_over() {
            return;
        }
        for number in withdrawn {
            let waits = self.world.waits_for(number);
            assert!(!waits, "the session still waits for the answer to use {number}");
        }
        if !self.world.orders.is_empty() {
            return;
        }
        let open: BTreeSet<_> = self.agent.open.keys().copied().collect();
        assert_eq!(self.world.open, open, "the home may answer what a call waits for");
        let left =
            open.iter().find(|open| self.world.settled.contains(&used(self.world.questions[open])));
        assert_eq!(left, None, "the session waits for this answer no more");
        let wants: Vec<_> = self.world.wants.keys().collect();
        let open: Vec<_> = self.agent.permits.open.keys().collect();
        assert_eq!(wants, open, "the home may answer what a call waits for");
        let left = self.world.wants.values().find(|(_, number)| !self.world.waits_for(*number));
        assert_eq!(left, None, "the session waits for this permission no more");
        let state = self.world.state();
        assert_eq!(state == AgentState::Idle, self.agent.turn.is_none(), "{state:?}");
    }
}
