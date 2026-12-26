# Why the model gave no answer

`amend/turn-failures`, 2026-12-25, for `wp1/no-answer` and the pull requests after it, which build it.
The plan named a reason for a CLI that is missing, too old or signed out, and for an account that the
vendor does not serve. A failed call to the model had none. For a plan whose limit is used up the
user heard "Sorry, I could not get an answer to that". On a computer that is offline, the CLI's
documented waits outlast the brain's 30 seconds of silence after about a minute: the user heard
nothing until then, and next that Claude Code took too long and is being restarted, which mends
nothing.

- Section 2.3 says what Eileen tells the user in each of the three cases, and that a question ends ten
  seconds after the first failed call if none gets through, however often it is asked again. The CLI
  goes on for about three minutes.
- It also says what she does when a call fails in the middle of the answer: she goes on where the
  CLI goes on, and says "Let me start again." when it asks for the whole answer anew.
- Section 3.3.3 gains a `Service` event for the brain and for a worker, with `FailedCall` and
  `ServiceProblem`, and `PlanUsage.on_credits` with `PaidCredits`, which says that answers cost paid
  usage credits, for which models and until when.
  Section 3.3.4 gains the error kind `NoAnswer`.
- Section 2.3 says what happens once credits pay: Eileen gives the answer that told her so, then stops
  and asks, and goes on only after the user's yes (the owner's choice, OWNER-DIRECTION.md 2026-12-25).
  A job that runs is interrupted and waits, since holding its next tool call as for an approval would
  end in a no after two minutes, and so in another call to pay for. It is built last, in a pull
  request of its own.
- A brain gives a call ten seconds to get any answer (section 2.3), in place of the CLI's three
  minutes, so that a network that swallows calls is named too.
- Section 3.3.8 says what gives each problem, when a retry starts the answer over, and that a retry
  no longer extends the 30 seconds of silence of a turn that was interrupted, or that fails for
  something the core is not told of.
- A worker whose CLI is missing gets a refusal of its own, `CliNotFound` (sections 3.3.3 and 3.3.8),
  as a brain has. Its job was told only that the worker stopped before it finished.
- Section 2.3 also says how a job names the cause, and that a fan-out whose agents fail for one cause
  outside them says it once.
- Invariants 4 and 19 (section 4.7) and WP3's second acceptance line (section 6.5) check these.

Contract change: the items above. `TurnDone` stays as it is, so everything recorded before still reads.
