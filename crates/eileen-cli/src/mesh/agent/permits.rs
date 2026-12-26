//! What an agent for another computer may do, and what its person is asked for (BUILD.md sections
//! 2.5, 2.12, 2.20 and 6.13, stage S2). It is the part of [`Agent`](super::Agent) that knows of
//! permissions, and has no IO either.
//!
//! - **One rule judges every call**, [`claude_tool_tier`], and a call that it finds harmless runs.
//!   The agent counts as one that has read from outside from its start, since nobody here knows
//!   where its task came from.
//! - **A yes is for one call.** The CLI hears `ask`, and then asks for the permission itself. That
//!   has to name a use that was held back, with the same tool and the same input. Only then does a
//!   request go to the agent's home.
//! - **What was shown is what runs**: the input that the rule judged, and never that of the CLI's
//!   second call or one from another computer.
//! - **A yes says what it is for.** Most are for one call. A person may let one that only runs the
//!   project's own code, such as a build, run again until the agent ends, and then only what the
//!   agent says about it may differ. That is over as well once the agent may have read what is not
//!   its own, which a build could pass on: the person did not know of it. Each request says so from
//!   then on, so a yes to it can last again. Nothing that the bypass mode allowed runs again after
//!   it.
//! - **What no yes allows** goes to the home too, since the person may have switched on the bypass
//!   mode there. If not, the agent hears why it may not. Nothing opens Eileen's own files. What the
//!   agent hears of the mode itself is in `permits/mode.rs`.
//! - **What the CLI asks for by itself** goes to the home in the same way. In its own bypass, in
//!   which only the mode has it, it still asks about some calls that this rule lets run. No list of
//!   them is whole, so any call that a guard's request stands for counts.
//! - **What wipes a home folder or a disk** takes the person's finger, each time and in that mode
//!   too.
//! - **Nobody is asked about what can be written better.** The agent hears how, and tries again. In
//!   the bypass mode there is nobody to spare, and it runs as it is.
//! - **Every request closes**: with its answer, once its time is over, with its use, with the turn
//!   and with the agent. Whatever closes it, the CLI's call gets one answer and never an error,
//!   which would be a broken tool to the CLI and no denial.
//! - **An answer that came just before the time was over counts**, also if it is heard after that.
//!   The home has it as given, so the agent does not hear that nobody answered.
//!
//! # Prior art
//!
//! Happy, Paseo and Codex are in `docs/wp/WP12-mesh.md`. vibe-kanban (09576b3e65) shows the name of
//! the tool and not what it is to do, and an approval that runs out ends the turn. In opencode
//! (c9250701) a request waits for ever, and a no to one ends all that the same message asked for.
//! As in both, the person's words go to the model with their no.

mod mode;
mod want;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use eileen_contracts::harness::{HookDecision, HookRequest};
use eileen_contracts::ids::WorkerSessionId;
use eileen_contracts::jobs::{JobKind, ObservedSource, Taint};
use eileen_contracts::mesh::{PermitBy, PermitEnd, Want, WantCovers, WantNeed};
use eileen_contracts::tools::worker::{Approve, ApproveReply, PendingAsk};
use eileen_core::tiers::{self, Takes, Why, Wipe, claude_tool_tier, takes};
use eileen_mesh::host::{CannotAsk, Covered};
use serde_json::Value;

use self::mode::Mode;
pub(in crate::mesh) use self::want::ANSWER_WITHIN_S;
use self::want::Around;
use super::{ASK_USER, Call, NO_TOOL, Out, Place};

/// The most calls that wait for a yes at once.
pub(super) const MAX_ASKS: usize = 8;
/// The most calls that may run again without a question.
pub(super) const MAX_AGAIN: usize = 64;
/// The most calls that run and that the CLI may still ask for by itself. It runs ten at once.
pub(super) const MAX_PASSED: usize = 32;
/// The longest name of a tool that goes to the log, in bytes. It is the session's word.
const MAX_LOGGED: usize = 128;

const NEVER: &str = "An agent may not do this.";
const NEEDS_A_YES: &str = "This needs a person's yes, and nobody can give one now.";
/// What the agent can do instead.
const GO_ON: &str = "Do not try the same in another way. Go on without it, or ask with ask_user what \
                     to do instead.";
/// What the agent hears before it is told how to write a call better.
const ANEW: &str = "This did not run, and nobody was asked about it.";
const TOO_LONG: &str = "This needs a person's yes and is too long for a person to read, so nobody \
                        was asked. Do it in smaller steps, or write it to a file in your folder \
                        first.";
const TOO_MUCH: &str = "This needs a person's yes and does too many things at once for a person to \
                        judge, so nobody was asked. Split it into several calls.";
/// The same in the bypass mode, which has no limit but this.
const TOO_LONG_TO_SEND: &str = "This is too long for the computer you work for, which has to allow \
                                it in the bypass mode too, so it did not run. Do it in smaller \
                                steps, or write it to a file in your folder first.";
const TOO_MANY: &str =
    "Too many of your calls wait for a person's yes. Wait for the answers first.";
const TWICE: &str = "This call waits for a person's yes already. Do not repeat it.";
const NOT_HELD: &str = "Nobody was asked about this call, so it did not run. Do not repeat it.";
const UNANSWERED: &str = "The person did not answer in time, so this did not run. Go on without it \
                          if you can. If not, end your turn with what you need them to allow.";
const WITHDRAWN: &str = "This was withdrawn before the person answered, so it did not run.";
const OUT_OF_REACH: &str = "The bypass mode allows this, but the computer you work for did not \
                            answer in time, so it did not run. That computer may be out of reach for \
                            a while. Go on with something else, and try this again later.";

/// The CLI's own tool for a question, which a session has that started under the bypass mode. A yes
/// to it holds no answer.
const CLIS_QUESTION: &str = "AskUserQuestion";
const ASK_WITH_OURS: &str = "Nobody sees a question that is asked with this. Ask it with ask_user, \
                             which reaches the person you work for.";

/// What becomes of a use of a tool in a turn that goes on.
#[derive(Debug)]
pub(super) enum Judged {
    /// It runs.
    Free {
        /// Whether it may read what is not the agent's.
        private_read: bool,
        /// What is asked if the CLI asks for it by itself, where it may.
        cli_asks: Option<Box<Ask>>,
    },
    /// It is refused with these words.
    Refused(String),
    /// It waits for a yes.
    Asks(Box<Ask>),
}

/// A use that only a yes lets run. It is small, as is all that a person can read.
#[derive(Debug)]
pub(super) struct Ask {
    /// The use, with the input that runs.
    pending: PendingAsk,
    want: Want,
    private_read: bool,
    /// Whether the request says that the agent may have read before what is not its own.
    has_read: bool,
    /// What the agent hears when nobody can say yes.
    refusal: String,
}

impl Ask {
    /// For the use that `hook` asks about, which runs in `folder` as far as Eileen goes. `None` when
    /// it is too long to ask for.
    fn of_the_cli(folder: &str, hook: &HookRequest) -> Option<Self> {
        let pending = PendingAsk::from_guard_ask(hook)?;
        let want = want::of_the_cli(pending.tool_name(), pending.input().get(), folder)?;
        let refusal = format!("{NEVER} {} {GO_ON}", want::CLI_ASKS);
        Some(Self { pending, want, private_read: false, has_read: false, refusal })
    }

    /// Whether no yes is enough for it.
    fn needs_the_mode(&self) -> bool {
        self.want.needs.contains(&WantNeed::Bypass)
    }

    /// Whether no person is asked about it either, since the mode alone decides.
    fn is_for_the_mode_alone(&self) -> bool {
        self.want.needs == [WantNeed::Bypass]
    }
}

/// What the agent's home said of a request.
#[derive(Debug)]
pub(super) struct Answer {
    /// What a yes is for; `None` for a no.
    pub(super) allowed: Option<WantCovers>,
    pub(super) by: PermitBy,
    /// Words for the agent. The CLI passes them on only with a no.
    pub(super) words: Option<String>,
}

/// An open request.
#[derive(Debug)]
pub(super) struct Open {
    /// The CLI's call for the permission.
    call: Call,
    ask: Ask,
    /// When its time is over; `None` once it was answered and that is on its way.
    until: Option<Duration>,
}

/// The permissions of one agent.
#[derive(Debug)]
pub(super) struct Permits {
    session: WorkerSessionId,
    place: Place,
    pub(super) mode: Mode,
    /// What the agent has read.
    taint: Taint,
    /// What was held back, and what the CLI has not asked for yet.
    held: Vec<Ask>,
    /// What runs, and what the CLI may still ask for by itself. The oldest is first.
    passed: Vec<Ask>,
    /// By the number its answer comes under.
    pub(super) open: BTreeMap<u64, Open>,
    /// What the calls are [known by](want::known_by) that may run again.
    again: BTreeSet<String>,
}

impl Permits {
    /// For an agent that starts now, which the bypass mode has `covered`.
    pub(super) fn new(session: WorkerSessionId, place: Place, covered: Covered) -> Self {
        Self {
            session,
            place,
            mode: Mode::new(covered),
            taint: Taint { sources: [ObservedSource::Web].into(), private_read: false },
            held: Vec::new(),
            passed: Vec::new(),
            open: BTreeMap::new(),
            again: BTreeSet::new(),
        }
    }

    /// The whole path of the folder that the agent works in.
    pub(super) fn folder(&self) -> &str {
        &self.place.folder
    }

    /// When to call [`Permits::tick`] at the latest.
    pub(super) fn due(&self) -> Option<Duration> {
        self.open.values().filter_map(|open| open.until).min()
    }

    /// What is to become of the use that `hook` asks about, in work of `kind`.
    pub(super) fn judge(&self, kind: JobKind, hook: &HookRequest) -> Judged {
        let HookRequest::PreToolUse { tool_name: tool, tool_input, paths, git, .. } = hook else {
            return Judged::Refused(NO_TOOL.to_owned());
        };
        if tool == CLIS_QUESTION {
            return Judged::Refused(ASK_WITH_OURS.to_owned());
        }
        let input = tool_input.get();
        let verdict = claude_tool_tier(&tiers::Call {
            kind,
            tool,
            input,
            paths,
            repositories: git,
            free: &[ASK_USER],
            taint: &self.taint,
            here: &self.place.here(),
        });
        let private_read = verdict.private_read;
        let free = || {
            let cli_asks = self.mode.can_enter().then(|| Ask::of_the_cli(self.folder(), hook));
            Judged::Free { private_read, cli_asks: cli_asks.flatten().map(Box::new) }
        };
        let takes = takes(&verdict);
        let never = match takes {
            Takes::Nothing => return free(),
            Takes::Yes(_) => false,
            Takes::Mode { finger: _ } | Takes::Never => true,
        };
        if verdict.reasons.iter().any(|reason| reason.why == Why::EileenTool) {
            return Judged::Refused(NO_TOOL.to_owned());
        }
        if !self.mode.is_on()
            && let Some(better) = verdict.rewrite()
        {
            return Judged::Refused(format!("{ANEW} {better}"));
        }
        let start = if never { NEVER } else { NEEDS_A_YES };
        // A better way helps only where a yes would.
        let better = verdict.wipes.as_ref().filter(|_| !never).and_then(Wipe::instead);
        let refusal = format!("{start} {} {}", want::because(&verdict), better.unwrap_or(GO_ON));
        let Some(needs) = want::needs(takes) else { return Judged::Refused(refusal) };
        let has_read = self.taint.private_read;
        let around = Around { folder: self.folder(), has_read, under_mode: self.mode.is_on() };
        let asks = want::want(tool, input, &verdict, needs, around)
            .and_then(|want| Ok((want, PendingAsk::from_guard_ask(hook).ok_or(TOO_LONG)?)));
        let (want, pending) = match asks {
            Ok(asks) => asks,
            Err(why) => {
                return Judged::Refused(self.too_much(why, never).map_or(refusal, str::to_owned));
            }
        };
        // The same line can do more than it did, as when a path of it leads elsewhere by now.
        if want.covers == WantCovers::SameCall
            && want::known_by(&want).is_some_and(|known| self.again.contains(&known))
        {
            return free();
        }
        // One that the mode alone allows since it is too much for a person: once the mode is over,
        // the agent can still split it.
        let too_much = !never && want.needs == [WantNeed::Bypass];
        let refusal = if too_much { TOO_MUCH.to_owned() } else { refusal };
        Judged::Asks(Box::new(Ask { pending, want, private_read, has_read, refusal }))
    }

    /// What the agent hears of a call that is too much to ask for, as `why` says, unless the reason
    /// is that `never` a yes allows it.
    fn too_much(&self, why: &'static str, never: bool) -> Option<&'static str> {
        match why {
            // In the mode only the length is a limit, but for what takes a person's finger there too.
            TOO_LONG if self.mode.is_on() => Some(TOO_LONG_TO_SEND),
            _ => (self.mode.is_on() || !never).then_some(why),
        }
    }

    /// The answer for a use that was `judged`, in a turn that goes on.
    pub(super) fn decide(&mut self, judged: Judged) -> HookDecision {
        let deny = |reason: &str| HookDecision::Deny { reason: reason.to_owned() };
        match judged {
            Judged::Free { private_read, cli_asks } => {
                self.reads(private_read);
                if let Some(ask) = cli_asks {
                    if self.passed.len() >= MAX_PASSED {
                        self.passed.remove(0);
                    }
                    self.passed.push(*ask);
                }
                HookDecision::None
            }
            Judged::Refused(reason) => HookDecision::Deny { reason },
            Judged::Asks(ask) if self.waits(ask.pending.tool_use_id()) => deny(TWICE),
            Judged::Asks(_) if self.held.len() + self.open.len() >= MAX_ASKS => deny(TOO_MANY),
            Judged::Asks(ask) => {
                // The model reads this if the CLI asks nobody.
                let reason = ask.refusal.clone();
                self.held.push(*ask);
                HookDecision::Ask { reason, words: None }
            }
        }
    }

    /// A call runs, and `private` says whether it may read what is not the agent's. The first one
    /// that may ends each yes that was to last.
    fn reads(&mut self, private: bool) {
        if private && !self.taint.private_read {
            self.taint.private_read = true;
            self.again.clear();
        }
    }

    /// Whether the use with the vendor's id `used` waits for a yes.
    fn waits(&self, used: &str) -> bool {
        let open = self.open.values().map(|open| &open.ask);
        self.held.iter().chain(open).any(|ask| ask.pending.tool_use_id() == used)
    }

    /// Takes the CLI's own call for a permission. `in_turn` says whether a turn goes on.
    pub(super) fn asked(
        &mut self,
        call: Call,
        args: &Value,
        in_turn: bool,
        now: Duration,
        out: &mut impl Out,
    ) {
        let asked = serde_json::from_value::<Approve>(args.clone()).ok();
        let fits = |ask: &Ask| asked.as_ref().is_some_and(|asked| asked.matches_ask(&ask.pending));
        let ask = take(&mut self.held, fits).or_else(|| take(&mut self.passed, fits));
        let Some(ask) = ask else {
            // An interrupt can leave such a call behind. In a turn that goes on, somebody asks for
            // something else than what the rule judged.
            let tool = asked.as_ref().map(|asked| logged(&asked.tool_name));
            tracing::warn!(
                ws_id = %self.session, tool, in_turn,
                "a permission was asked for that fits no use that the rule judged"
            );
            let why = if tool == Some(CLIS_QUESTION) { ASK_WITH_OURS } else { NOT_HELD };
            return deny(call, why, now, out);
        };
        if self.held.len() + self.open.len() >= MAX_ASKS {
            return deny(call, TOO_MANY, now, out);
        }
        match out.want(ask.want.clone()) {
            Ok(number) => {
                let tool = logged(ask.pending.tool_name());
                tracing::info!(ws_id = %self.session, number, tool, "an agent asks for a permission");
                let until = now.saturating_add(Duration::from_secs(ask.want.waits_s.into()));
                self.open.insert(number, Open { call, ask, until: Some(until) });
            }
            Err(why) => {
                let words: &str = match why {
                    CannotAsk::Nobody | CannotAsk::NoBypass => &ask.refusal,
                    CannotAsk::TooLong => {
                        self.too_much(TOO_LONG, ask.needs_the_mode()).unwrap_or(&ask.refusal)
                    }
                    CannotAsk::TooMany => TOO_MANY,
                    CannotAsk::Ended => WITHDRAWN,
                };
                deny(call, words, now, out);
            }
        }
    }

    /// Settles the request `number` as the agent's home says. Gives the vendor's id of the use that
    /// may run now, if one may.
    pub(super) fn answered(
        &mut self,
        number: u64,
        answer: Answer,
        now: Duration,
        out: &mut impl Out,
    ) -> Option<String> {
        // One that closed while its answer was on its way has had its own.
        let Open { call, ask, until: _ } = self.open.remove(&number)?;
        let Answer { allowed, by, words } = answer;
        tracing::info!(ws_id = %self.session, number, ?allowed, ?by, "a permission was answered");
        let Some(allowed) = allowed else {
            deny(call, refused(&ask, by, words.as_deref()), now, out);
            return None;
        };
        // FIXME(BUILD.md 6.13, S2): look the paths up again first, and refuse when one leads
        // elsewhere by now, since a link may have changed while the person read. Only the runtime
        // can look, and it does so for a hook alone. It needs a way to place the paths of a call
        // again when the core or a node asks for that.
        self.reads(ask.private_read);
        // The answer says so, and never the request, which only says what may be answered. Whoever
        // gave it did not know of what the agent may have read since it asked.
        let knew = ask.has_read == self.taint.private_read;
        if allowed == WantCovers::SameCall && knew && self.again.len() < MAX_AGAIN {
            self.again.extend(want::known_by(&ask.want));
        }
        let used = ask.pending.tool_use_id().to_owned();
        call.answer(ApproveReply::allow(ask.pending).text(), false, now, out);
        Some(used)
    }

    /// Closes what nobody answered in time.
    pub(super) fn tick(&mut self, now: Duration, out: &mut impl Out) {
        let is_over = |open: &Open| open.until.is_some_and(|until| until <= now);
        self.close(is_over, PermitEnd::Expired, now, out);
    }

    /// The use with the vendor's id `used` has a result, so the session waits for nothing about it
    /// any more.
    pub(super) fn done(&mut self, used: &str, now: Duration, out: &mut impl Out) {
        self.mode.read(used);
        let is_it = |ask: &Ask| ask.pending.tool_use_id() == used;
        for asks in [&mut self.held, &mut self.passed] {
            asks.retain(|ask| !is_it(ask));
        }
        self.close(|open| is_it(&open.ask), PermitEnd::Withdrawn, now, out);
    }

    /// The session waits for no permission any more.
    pub(super) fn withdraw(&mut self, now: Duration, out: &mut impl Out) {
        self.held.clear();
        self.passed.clear();
        self.close(|_| true, PermitEnd::Withdrawn, now, out);
    }

    /// Closes each request that is `such` a one, for the home and for the session.
    fn close(
        &mut self,
        such: impl Fn(&Open) -> bool,
        how: PermitEnd,
        now: Duration,
        out: &mut impl Out,
    ) {
        let mut answered = BTreeMap::new();
        for (request, open) in self.open.extract_if(.., |_, open| such(open)) {
            let counts = out.give_up(request, how);
            if how == PermitEnd::Expired && !counts {
                answered.insert(request, Open { until: None, ..open });
                continue;
            }
            let Open { call, ask, until: _ } = open;
            let words = if how != PermitEnd::Expired {
                WITHDRAWN
            } else if self.mode.is_on() && !ask.want.needs.contains(&WantNeed::Finger) {
                // The mode would have answered at once.
                OUT_OF_REACH
            } else if !ask.is_for_the_mode_alone() {
                UNANSWERED
            } else {
                // Nobody was asked.
                &ask.refusal
            };
            deny(call, words, now, out);
        }
        self.open.append(&mut answered);
    }
}

/// Takes the first of `asks` that is `such` a one.
fn take(asks: &mut Vec<Ask>, such: impl Fn(&Ask) -> bool) -> Option<Ask> {
    let at = asks.iter().position(such)?;
    Some(asks.remove(at))
}

/// Denies the CLI a permission.
fn deny(call: Call, why: impl Into<String>, now: Duration, out: &mut impl Out) {
    call.answer(ApproveReply::deny(why).text(), false, now, out);
}

/// What the agent hears of a no to `ask`.
fn refused(ask: &Ask, by: PermitBy, words: Option<&str>) -> String {
    let (mut said, who) = match by {
        PermitBy::Person => {
            (format!("The person said no to this, so it did not run. {GO_ON}"), "They say:")
        }
        PermitBy::Bypass | PermitBy::Rule | PermitBy::Other => {
            (ask.refusal.clone(), "The computer you work for says:")
        }
    };
    if let Some(words) = words {
        said = format!("{said} {who} {words}");
    }
    said
}

/// The name of a tool for the log.
pub(super) fn logged(tool: &str) -> &str {
    tool.get(..tool.floor_char_boundary(MAX_LOGGED)).unwrap_or_default()
}
