# How a permission travels between two computers

`amend/mesh-permits`, 2026-12-24, for WP12's stage S2. Section 3.3.18 gains the request
`agent.permit` and the entries `wants` and `permitted`. Its rule 4 now says who answers what an
agent on another computer needs a permission for, what a yes is for, and why none can count for a
call that its reader was not shown whole. An agent now also names the computer that started it,
which alone can permit it something. For the bypass mode of section 2.20 it gains the request
`agent.mode` and the event `agent.mode_ended`. Its new rule 5 says that a yes of that mode counts on
a node only while the node shows the mode, that somebody there can end it, and what holds after a
cut link or a new start. Rule 3 now has what narrows a permission said by a word, since an older
release passes over a field. Nothing sends or answers these yet. Contract change:
`eileen-contracts::mesh`, which is provisional, gains `PermitAgent`, `PermitAnswer`, `PermitBy`,
`PermitEnd`, `Want`, `WantText`, `WantNeed`, `WantCovers`, `WantReason`, `ModeNow`, `Bypass`,
`BypassCovers`, `BypassEnds`, `ModeEnded`, the module `can`, `Agent::wants`, `Agent::home`,
`AgentEvent::Wants` and `AgentEvent::Permitted`, and `eileen-contracts::ids` gains `BypassId`.
