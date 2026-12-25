# WP16: Outside agents

The living plan for work package 16 of [BUILD.md](../BUILD.md) section 6.17: any agent the user
connects uses Eileen's desktop and app tools, under Eileen's own controls (decision D105, section
2.19). The agent doing the work keeps it current.

## Goal

Codex, Claude Code, an editor or a script calls the tools through `eileen-shim`, once the user has
connected it, with the tiers, consents, input lock and stop that hold for Eileen's own workers.
**No agent can connect yet.** Slice S1 comes first; what is here so far is the first part of the pure
rules, which touch no file of the slice.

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

- [x] The first part of the rules, in `eileen_core::guest`: who is connected and at which level
  (`table`, `level`), and who counts as the user (`user`). Pure, with time and every fact passed in.
  The rules were removed or bent one at a time, 46 edits in all, and a unit test notices each.
- [ ] The rest of the rules, a pull request each: what becomes of a call (`job`), what the user is
  asked about it, and what their stop does (`stop`). They are written.
- [ ] Item 1, in `eileen_sim::guest`: invariant 18 in every state of a few scenes, and on every pull
  request seed. It is written.
- [ ] One stop through this machine and WP15's in one step, of item 5, in the simulator.
- [ ] The contract types, by amendment, once S1 has passed. Then the role, the key and the
  question; the level Actions tool by tool; the agents' own stop; the reference; See and control.

## What was read

All on 2026-12-24. D105 lists what was read for the plan itself.

| Read | What it does | Here |
|---|---|---|
| Playwright's MCP server 0.0.88 and playwright-core 1.66.1 (`crExtensionTransport.ts`, `extensionContextFactory.ts`) | The page that asks to connect shows the name the client gives itself, and a token in the environment skips the question | The name is the user's word, and the key follows the question instead of replacing it |

## Decisions

The rules themselves are section 2.19's. These are the reasons for what it left open.

- **A key is judged when a program brings it.** So a wrong clock closes nothing that is open and
  loses nothing: the agent stays in the list, and connecting it anew is one question.
- **What only the user can do takes a `User`.** It is made in one function from the source of a
  command, with no arm that catches all, so a new source has to say whether it is the user.
- **Sixteen ended keys.** Every list has an end. Past this one an old key is reported as unknown.

## Left to the parts to come

- The start taint (`Web`, and `private_read`), the lock's order behind the user's own requests and
  the silence while muted or in a call belong to the core that will hold this machine.
- The system's own check of the person, such as Touch ID, is to answer approvals as well (#1116). It
  is no source of a turn, so `User` then gets a second way to be made, from that check alone.
- Worth trying then: show the line with the program's path again when another program uses the key.
