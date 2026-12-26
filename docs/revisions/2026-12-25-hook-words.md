# Eileen can tell a worker something while it works

`amend/hook-words`, 2026-12-25, for the bypass mode (decision D109). Section 2.20 has each agent
hear that everything is allowed and until when, and hear when that has ended. A session of the
claude CLI had no way to hear it in the middle of a task. Eileen holds a user line back until the
turn is over, so that each has a turn and a result of its own, and the guard's answer to a call held
only a decision and its reason, which the model does not read when the call goes on. Section 2.5 now
lets the answer to `PreToolUse` bring words for the model beside the decision, in the CLI's own
field for that. It says whose words these are, that they decide nothing, and how long they may be.
Section 2.20 says when an agent hears them. What the core tells its own workers comes with the mode
there.
Contract change: `HookDecision` gains `Tell { words }`, which decides nothing, and its `Ask` gains
`words`, which a record from before this lacks and which then reads as none. `MAX_HOOK_WORDS` is
new.
