# WP16: Outside agents

The living plan for work package 16 of [BUILD.md](../BUILD.md) section 6.17: any agent the user
connects uses Eileen's desktop and app tools, under Eileen's own controls (decision D105, section
2.19). The agent doing the work keeps it current.

## Goal

Codex, Claude Code, an editor or a script calls the tools through `eileen-shim`, once the user has
connected it, with the tiers, consents, input lock and stop that hold for Eileen's own workers.
**No agent can connect yet.** Slice S1 comes first; what is here so far are the pure rules and
their proof in the simulator, which touch no file of the slice.

## Branch, dependencies and files

- Branch: one per pull request. The pure rules depend on WP1 alone. The rest depends on slice S1,
  the approvals of section 2.5, the handlers of WP5 and WP6, and the ground of the `session` role.
- That ground is WP12's, for Mesh, and it is there: #1015 brought `run\session.json` and the shim that
  finds Eileen by it, and #1016 refuses what another run of Eileen started. The `guest` role builds
  on both and adds the role, its key and its tools. Nothing of theirs is built here.
- Owns: the `guest` modules of `crates/eileen-core` and `crates/eileen-sim`, the `eileen agents`
  commands, the generated tool reference, `scenarios/guest/` and this file.
- `ids::AgentId` and `contracts::mesh` are about agents on the user's other computers (WP12). An
  outside agent goes by the name the user gave it, which follows the rule of a `Route`, and its
  contract types get names of their own when they come.

## Done when

The seven items of section 6.17's acceptance, each recorded under Progress with its evidence. In
short: (1) invariant 18 in the simulator; (2) the dispatcher refuses every wrong key and caller;
(3) a scripted client's calls are all answered within 50 s and act once; (4) Claude Code, Codex and
a third client connect with the entry Eileen shows; (5) one "stop" reaches a desktop job, a handoff
and an outside agent in one step, and the agent itself is told; (6) at most 20 ms on top of a tool;
(7) the tool reference is generated, and a tool changes only by addition.

## Progress

- [x] The rules, in `eileen_core::guest`: who is connected and what it may do (`table`, `level`),
  what becomes of a call (`job`), who counts as the user (`user`) and what their stop does (`stop`).
  Pure, with time and every fact passed in. The rules were removed or bent one at a time, 305 edits
  in all, and a unit test notices each.
- [x] Item 1 but for its last clause, in `eileen_sim::guest`: invariant 18 in every state of thirteen
  scenes (321,391 states) and on every pull request seed (200,000 turns each, which are decades of
  use). Each of 31 broken cores is found by a scene, in one to seven steps, and by most of the seeds.
  That no URL is vouched for because an agent opened it waits for `url_vouched` (WP1) and the ledger
  (WP7), which hold what it is about. What the bypass mode changes, which the invariant allows for,
  is still to come (see the last section). One seed runs again with
  `cargo xtask sim --profile guests --seed <n>`, and `--minutes <n>` runs random ones.
- [x] One stop reaches a screen driver (WP15) and an outside agent in one step, of item 5
  (`eileen-core::it::one_stop`). A desktop job joins them, in the simulator, once `Core::step` holds
  all three.
- [ ] The contract types, by amendment, once S1 has passed. Then the role, the key and the
  question; the level Actions tool by tool; the agents' own stop; the reference; See and control.

## What was read

All on 2026-12-24. D105 lists what was read for the plan itself.

| Read | What it does | Here |
|---|---|---|
| The MCP SDK for TypeScript 1.32.3, [`protocol.ts`](https://github.com/modelcontextprotocol/typescript-sdk/blob/430ae35504035ccc309a7d199c74a12c20dd2962/src/shared/protocol.ts) | A request has 60 s by default. When they are over, or its caller gives up, the client forgets the request and sends `notifications/cancelled`; the server aborts the handler and answers nothing | Hence an answer within 45 s, and a call taken back is cancelled and gets none |
| Desktop Commander 0.3.9 at 71c34b2 (`config`, `terminal-manager`) | Answers within 50 s, because one capped at 60 s came just after the client had gone ([#447](https://github.com/wonderwhy-er/DesktopCommanderMCP/issues/447)). The process goes on, and another tool reads the rest | The same call gets the rest, so an agent needs no second tool to learn of. No approvals there |
| OpenClaw 2026.12.20 (`src/gateway/exec-approval-lifecycle.ts`, `docs/tools/exec-approvals.md`) | Registers a question, then waits; no answer in 30 min is a denial; a yes for once is consumed; a standing one is bound to the exact agent and operation and checked on every use; a decision is kept 15 s for who asks late | Taken, but for two things. There a command that was approved late runs by itself; here nothing runs until the agent calls again, since it may have gone on to something else. And nothing there stops an agent from asking on after noes |
| Chromium's [auto-blocker](https://chromium.googlesource.com/chromium/src/+/cff8ad5/components/permissions/permission_decision_auto_blocker_unittest.cc) for permission prompts | After three dismissals, or four prompts ignored, a site cannot ask for a week; the count outlives a restart, and only the user clears it | Three in a row, a prompt ignored counted like a No, kept over a restart, cleared by the user alone |
| Playwright's MCP server 0.0.88 and playwright-core 1.66.1 (`crExtensionTransport.ts`, `extensionContextFactory.ts`) | The page that asks to connect shows the name the client gives itself, and a token in the environment skips the question | The name is the user's word, and the key follows the question instead of replacing it |
| MCP's [tasks extension](https://modelcontextprotocol.io/seps/2663-tasks-extension), final | A server answers a call with a task, which the client asks about until it is over | The same idea as "still running", by protocol. Few clients have it, so it comes later, in the shim and beside the rule that works with all |

## Decisions

The rules themselves are section 2.19's. These are the reasons for what it left open.

- **A call and what it asked for are two things.** An agent's client gives up and calls again, so
  what was asked for outlives the call. That one idea gives the late yes, the kept result and the
  second track. The alternative, an answer that carries an id to ask about, needs every agent to
  learn a protocol of ours, and most would simply call again.
- **Nothing starts without a call waiting for it.** So an agent that went away sets nothing off,
  whatever the user answers later, and a yes costs nothing if nobody comes for it.
- **A call that is taken back is cancelled, but its question stays.** The agent's own Stop sends
  the same message as a client that gave up, and in both cases nobody waits for the action, whether
  this call started it or an earlier one. The question is the user's, though: agents that run once
  and exit would otherwise never get a yes.
- **A later same call takes the place of one that waits for the user, and of nothing else.** The
  user is asked once, and what starts then goes by the later call's facts. But two calls for the next
  track are two tracks, so a run belongs to the call that waits for it.
- **A call is the machine's from its arrival.** The core needs a moment to find out what a call acts
  on, and a stop can come in that moment. Held anywhere else, the call would come in after the stop
  that should have ended it, and its 45 s would begin late. So it comes in two inputs, the call and
  then its facts, and the machine asks for the second.
- **That moment costs nobody anything.** It is the core's own, so what a call can have is decided by
  when it came. A result that lapsed in that moment would be an action done twice, and a yes that did
  a second question. So what was kept when a call came is kept until the core knows what the call is
  about, and of several same calls the last to come gets it, or waits for the user, whichever the core
  finds out about first.
- **A result counts however late it is heard.** Every other input first acts on the waits that are
  over. A result is taken before them, since what is done is done: an agent told that its action ran
  too long and was stopped would do it again. For the same reason it takes the place of that word
  while nobody has been told.
- **A yes is for the target the user saw.** When the same call acts on another one, or asks for
  another reason or none, what the user said is void, a No included.
- **The end comes before "come back".** When a call's 45 s and the end of its question or run fall
  together, or the computer slept through both, the agent hears the end.
- **An unanswered question counts as a No**, and so does one that the agent's own next call took down,
  whatever that call needs. Otherwise an agent could keep a card on the screen all day by asking on.
  A yes sets the count back.
- **A run ends after 10 minutes.** No tool of the two levels runs that long, so this is only for one
  that hangs; without it a hung tool would hold the input lock and the job for good.
- **A stop keeps what was decided or done before it.** Told "the user stopped this", an agent would
  otherwise not know that its last action had run. What the stop cut off while no call waited leaves
  word of that, since the call that comes for its result would start it anew. A yes that was not used
  is void, because the user's last word is the stop.
- **A plain stop lasts over a restart.** The user has not said "continue", and a crash is no reason
  to take it for said. An agent's open job lasts over one too, or a stop right after it would miss
  an agent at work.
- **No yes lifts a stop it does not speak of.** Connecting an agent anew lets it go on, and the
  question says so while a stop is in force. A stop that comes while the question is open is not in
  it, so the stop ends the question. A program that disconnected a stopped agent could ask to connect
  it as if nothing had been, so no program may ask after that.
- **A refused call opens the job and counts as being at work.** An agent that keeps calling after a
  plain stop is still going, and the next stop should reach it.
- **Of several connections the worst counts.** The window that was not reached may be the one that
  goes on.
- **After a plain stop Eileen speaks of one case only**, an agent that is there, was at work and was
  not reached. "Stop" is said many times a day, and mostly about something else.
- **Time that the computer slept is time.** A job whose ten minutes without a call passed in a sleep
  is over, and a plain stop after it does not close the tools, as after any ten quiet minutes. "Stop
  Codex" always does.
- **A key is judged when a program brings it.** So a wrong clock closes nothing that is open and
  loses nothing: the agent stays in the list, and connecting it anew is one question.
- **Only `User` stops, goes on, raises and clears.** It is made in one function from the source of
  a command, with no arm that catches all, so a new source has to say whether it is the user.
- **Sixteen ended keys, 256 allowed places.** Every list has an end. Past the first, an old key is
  reported as unknown; past the second, a yes counts once.

## Surprises

- A check written by the author of the rules has the author's gaps. Readers who had only the text and
  the code found each time what the unit tests and the simulator had both passed, because the check
  did not ask for it either: that a stop missed an agent whose every call had been refused, and then
  that it missed a call the core was still finding out about, which ran after the stop. The second
  could not show, since a call and its facts were one input: what a model takes as given, it cannot
  find fault with.
- A third reader went for the moment in which the core finds out about a call. There the agent lost
  what was kept for it, or the user was asked twice, and the check had made the same choices as the
  rules. Each of those old behaviours was put back by itself afterwards, and the simulator now finds
  every one.
- The search found what no reader had, in four steps: a yes to connecting an agent anew lifted a
  stop that came after the question. Reading section 2.19 against the code once more found the last
  one: after a yes to one program, another could ask again for an agent the user had stopped.
- The search also showed that the timer mattered: with two waits ending in one step, the order in
  which they were looked at decided what the agent was told. The rule on the end came from there.
- A state holds ages and not instants, or no two states would ever be the same. `earlier_by` moves
  the machine back in time in place of moving the clock on.
- One seed does not reach all there is, however long it runs, since its agents have habits. The test
  asks that of the pull request seeds together, and that most of them find each broken core.

## Left to the parts to come

- The start taint (`Web`, and `private_read`), the lock's order behind the user's own requests and
  the silence while muted or in a call belong to the core that will hold this machine.
- The system's own check of the person, such as Touch ID, answers approvals too (decision D108). It
  is no source of a turn, so `User` gets a second way to be made, from that check alone. While one
  is open the desktop server sends no input, which for this machine is an input lock that is taken.
- The bypass mode (decision D109) covers an outside agent only when the user names it. For this
  machine that is one more fact about a call: it needs no yes, unless it wipes a disk or the home
  folder. The levels, the stop and the limits on calls hold as before. Still to be built here: an
  open question that the mode covers is answered yes when it begins, and a call that waits for the
  lock when it ends is judged again.
- The target of a call is found again when it runs, by the desktop server, as for any approval.
- Private windows and private apps are left out where the facts are read (WP5).
- A run that is cancelled is over for this machine, though it may take a moment to end. So the
  servers that do the work have to bound what runs at once, however fast an agent calls and gives up.
- Worth trying then: show the line with the program's path again when another program uses the key.
