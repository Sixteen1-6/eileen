# WP8: HUD, first run and Claude integrations

The living plan for work package 8 of [BUILD.md](../BUILD.md) section 6.10: the HUD, the first
run's surface and the Claude plugin. The agent doing the work keeps it current.

## Goal

The first pull request probes the renderer on the owner's PC (DirectWrite into Direct2D on a
DirectComposition surface, and the colour-keyed GDI fallback) with `WDA_EXCLUDEFROMCAPTURE` on
exactly that window type, measures its idle cost with `cargo xtask measure-idle`, and records the
choice here.

Then:

- `eileen-hud`: the platform-neutral layout from `HudState` to a draw list, with insta snapshots,
  the HUD protocol with its `physical` flag, and the accessibility test that maps every clickable
  input to a grammar entry or a hotkey.
- `eileen-hud-win`: the overlay and the strip, Raw Input so only physical clicks count, per-monitor
  DPI, the DWM thumbnail, dropped voice clips, and hiding in presentation and full-screen states.
- The Claude plugin of the claude-mods report: the plugin `eileen`, the handoff skill, the session
  shim, the `Notification` and `Stop` command hooks, a display-only mod, and the root marketplace
  file. The mod never answers `tool.check`, never approves, never submits prompts and never calls
  the model.
- From D77: the notes, held-note review and receipt panels, the first-run privacy line and the
  "tidy my notes" offer.

`integrations/claude-plugin/` does not exist yet. Section 4b.4 and `xtask/tidy/guidance.toml`
list it for a nested `AGENTS.md` (TypeScript, the never-gating rule, plugin validation), which
comes with the folder.

## Branch, dependencies and files

- Branch: `wp8/<topic>`.
- Depends on: WP0 phase A, WP1, WP2, WP3, WP4 and WP7. Wave: W5. Desktop: yes.
- Owns: `crates/eileen-hud`, `crates/eileen-hud-win`, `integrations/claude-plugin/`,
  `.claude-plugin/marketplace.json`, `scenarios/hud/`, `scenarios/claude-plugin/`, the fuzz target
  `hud_line` with its corpus and regressions, and this file.

## Done when

The acceptance list of BUILD.md section 6.10, items 1 to 12, each recorded under Progress with its
evidence when it holds. The lines below are reminders; the full text in BUILD.md is the bar.

1. Draw-list snapshots for every `HudState` variant, and the HUD survives being killed and
   restarted with the current state.
2. On the owner's PC: the HUD never takes focus, clicks pass through, only physical clicks on the
   strip approve, screenshots exclude it, and the thumbnail works.
3. The idle footprint of `eileen-hud.exe`, idle and while updating ten times a second, recorded.
4. The HUD mic button stops capture, the settings panel's changes undo, and a mute key another
   process owns is refused.
5. The first run end to end on the owner's PC: tour, skip and the surprise path by click and by
   voice, every ending deleting what it should, and no demo phrasing kept.
6. `claude plugin validate --strict` and `claude plugin test` pass, with no gating hook and only
   the reviewed hooks and host calls.
7. On the owner's PC: `/eileen:handoff`, `session_say`, the permission-prompt notice that never
   answers or delays the prompt, `session_ask`, and `--notify` always exiting 0.
8. The fuzz target `hud_line` runs clean for 10 minutes (`long.yml`).
9. The accessibility test passes, and draft review, route proposals and an error's Fix button work
   from their panels on the owner's PC.
10. The about panel lists every component and model of `NOTICE` and `models.toml` with its
    licence, and a test fails if `NOTICE` gains an entry the credits lack.
11. The machine panel and chip: snapshots for WP0's three fixture machines, controls through
    `SetSetting`, and endpoint names only on the panel.
12. The notes and receipt panels (D77): snapshots, keep and drop by click and by voice, and no held
    note spoken unprompted.

Every pull request also meets the rules section 6.1 sets for every package.

## Progress

The renderer probe (the first pull request in BUILD.md's order) needs the owner's Windows PC and
is still open. The platform-neutral parts that need no window are built ahead of it, on Linux:

- The protocol (#311): `eileen_hud::protocol`, the HUD's reader and writer for both line kinds.
  A blank line, one over `MAX_LINE_BYTES` without its ending, holding a second line break, not
  valid JSON throughout, of another version or of the wrong shape, or a state with more than 8
  jobs or 3 suggestions, is refused whole with an error that never quotes the line. The `hud_line`
  fuzz entry reads every input both ways and checks that an accepted line writes back to one line
  that reads the same, with a seed corpus of every `HudInput` kind, two states and seven refused
  lines, replayed by `it::fuzz_corpus` (acceptance 8 still needs its 10 minute `long.yml` run).
- The draw list and the layout's first part: `eileen_hud::draw` (two layers, the overlay and the
  strip, of fills, strokes, text boxes, icons and the strip's hit areas, in physical pixels) and
  `eileen_hud::layout` (the column in each corner, scaled by DPI and `hud.scale` together, with
  the strip's mic button, state and level, the indicators row, and both themes), pinned by insta
  snapshots and checked to stay on its window and the work area at each corner, in both themes,
  at scales from 50 to 300 percent and DPI from 100 to 250 percent, on work areas down to 200
  pixels wide, where the whole column scales down to fit.
- Approvals and jobs: the strip holds every control, so it grows from the mic row with up to
  three approvals (tier stripe, summary, Allow and Deny, the voice hint and the countdown to the
  default decline from the HUD's own clock, which `layout` now takes) and a count of the rest,
  then "Start anyway" for each queued job. The overlay stacks the jobs (ordinal, name, route,
  status or paused, last line, progress, focus) after the indicators. Snapshots and the sweep
  cover them; no two hit areas overlap.
- Speech, the lease and the thumbnail: the strip adds the conversation ring around the mic,
  the lease countdown, or "You took over, I stopped" with Continue (`ContinueDesktopJobs`), what
  was heard (greyed with "Not for me? Click if it was" and a `RunHeardLine` hit when not
  addressed; live words keep their newest part), and the watched window's label and 16:9 DWM
  thumbnail slot (`Item::Thumbnail`). The overlay adds who holds the input lock, what Eileen is
  saying in up to three lines, and up to three suggestions under "Try saying". The sweep's
  crowded state carries all of them.
- The machine panel and chip (toward acceptance 11): panels sit on the strip after the other
  controls, because each has Close (`DismissPanel`), as a title row and blocks read top to
  bottom; on a short work area the blocks that fit stay and a line counts the rest. The machine
  panel shows the summary, what the live re-check let go and why, every plan row with its value,
  reason and whether it is automatic or the user's (an override over the budget in the warning
  colour, and "Back to automatic", which sends `SetSetting` with `"auto"`), the optional
  features, the facts, the audio endpoints and the last measurements. The chip is its own
  overlay row after the indicators, in the chip's words, and the strip leaves room for it.
  Snapshots cover views shaped like WP0's three fixture machines and a paused spare; tests
  check that every control goes back to automatic or closes, and that endpoint names appear
  only on the panel. The accessibility half of acceptance 11 waits for WP7's grammar.
- The text panels: the brain's `---hud---` part (headings, bullets, numbered items, fenced
  lines and paragraphs, at most 64 blocks, then "The rest was cut."), what Eileen learned and
  knows, a scenario share's preview with its redaction count, a job's changes, a settings
  proposal, an error with its fix, the about panel with each credit's licence and attribution,
  and a question from the user's own Claude session. Their only control is Close; each says how
  to answer by voice where it asks something. Acceptance 10 stays open: the about panel is cut
  like any panel on a short work area, so listing every credit of `NOTICE` and `models.toml`
  needs a way to page through it, and the test against `NOTICE` comes with the credits'
  generator.
- The pick panels: a confirm panel with its image and options, a contact sheet of up to nine
  numbered images in rows of three, a drafted skill's review, a route proposal and the voice
  picker. Options and images answer with `Answer` and their place; a question's options and a
  sheet's images are kept or cut together, and a confirm panel drops its image before its
  answers, so a short work area never shows some answers without the rest. A draft held line
  by line shows each held line in the warning colour with "Approve line <n>" under it; a draft
  held whole has "Approve the draft" after its last line, so the button shows only when the
  whole draft fits, never past 200 lines and never when one line needs more than 12 rows. A
  line too long to show whole says it cannot be approved there. Untrusted text goes through
  `eileen_contracts::desktop::sanitize` first, so bidirectional and invisible characters
  cannot change what the user approves. A route proposal shows the registry's fields, a
  publisher that is not the app's maker in the warning colour, and Claude's note apart, marked
  as not checked, and says to answer "add that server"; the voice picker says what to say for
  each voice. Images are a new draw item, `Item::Image`, by blob reference. The text estimate
  now counts East Asian wide characters and emoji as two.
- The first run's row: the choices on offer as buttons ("Take the tour", "Skip", "Show me
  something cool"), each sending `FirstRun` with the consent box as it shows; the box and its
  sentence from BUILD.md section 2.8 under "Show me something cool", where a click on either
  sends `ConsentOwnVoice` with the other value; a line with the phrases that make each choice by
  voice, and "yes, use my voice" while the box is empty; "Getting ready" with a bar while the
  demo's lines render, never naming what is prepared; and the reveal's question. The row is kept
  or cut whole, and the voice-rendering indicator stays off while "Getting ready" shows, since it
  would say what is being prepared. Toward acceptance 1; the intent outline, the Back button and
  section 2.9's "Save a test" button follow.

## Surprises

- The renderer's interface is WP0's provisional `eileen_platform::HudSurface::draw(&DrawList)`
  (BUILD.md section 3.4), whose `DrawList` holds only fills, one-line text at a point and images:
  no layers for the overlay and the strip, no strokes, icons, text boxes or hit areas, and the
  strip needs the hit areas to turn a physical click into a `HudInput`. The crate table also lets
  `eileen-hud` depend on `eileen-hud-win` but not on `eileen-platform`, whose trait it drives.
  The layout's draw list therefore lives in `eileen_hud::draw` for now. Before the HUD process is
  built, an amendment gives `eileen_platform::DrawList` this shape (or moves it there) and
  settles how `eileen-hud` reaches the trait.

- BUILD.md section 3.3.6 lists the inputs the core ignores unless physical: approvals, mute
  changes, heard lines, draft and line approvals, "start it anyway" and first-run consent. It
  leaves out `ContinueDesktopJobs`, which lifts the pause after the user took over. The HUD sends
  the `physical` flag with every input either way; whether the core should require it for that
  one is for the owner.

- `HudPanel::Error` carries no error id, so its Fix button cannot send `HudInput::Fix { error }`
  (acceptance 9: "an error's Fix button runs its fix"). Until an amendment adds the id, the
  panel says `Say "fix it" to <label>`. The same holds for a settings proposal: `HudInput` has no
  way to answer a `ProposalId` by click, so the panel says "Say yes to apply it.", and a Claude
  session's question has no option to click, so it says "Answer by voice."

- `HudInput::Answer` says it answers route proposals too, but its id is a `u64` and
  `HudPanel::RouteProposal` carries a `RouteProposalId`, so the panel says to answer "add that
  server" by voice. `HudPanel::VoicePicker` carries a sample per voice, but no `HudInput` plays
  one and the picker has no id to answer, so each voice says its "use <voice>" phrase. The
  reveal's three answers (keep it, pick another voice, back to the default) have no `HudInput`
  either, so the reveal is answered by voice. `DraftReview.held_lines` does not say where line
  numbers start or how lines are split; the HUD counts from 1 over `str::lines` (a lone carriage
  return or U+2028 does not start a line), as `ApproveSkillLine` does, and the core and
  `eileen-learn` must count the same way. It also gives no flag for a draft held whole, so the HUD
  reads an empty `held_lines` that way.

- A draft held whole that is taller than the work area, or has a line longer than 12 rows,
  cannot be approved from its panel, because panels have no paging yet (the about panel has the
  same gap, acceptance 10). Acceptance 9 needs draft review to work from its panel, so paging
  comes before it. "The whole draft shows" also rests on the layout's generous text estimate;
  the renderer should report a text it had to trim in a draft panel, so the HUD can hold the
  button back even when the estimate was wrong.

## Decisions

- The first run's row comes right after the mic, before approvals: it is the first thing the
  user answers. It keeps its height when the box is ticked or emptied: in the bottom corners a row
  that shrank with the tick would move "Show me something cool" down to where the box was, and a
  second click on the box would start the recording (`ticking_or_emptying_the_box_moves_nothing`).
- The first run's consent box: the core holds the one tick, and a click on the box is an input of
  its own, `HudInput::ConsentOwnVoice`, which BUILD.md section 3.3.6 gains with the amendment
  that pins the `hud` module.
  - **Read.** Codex's
    [cloud_feedback_consent.rs](https://github.com/openai/codex/blob/7a0bcab5565c6d03567ea54057d93ffe0a8bcf56/codex-rs/tui/src/bottom_pane/cloud_feedback_consent.rs)
    and
    [bottom_pane/mod.rs](https://github.com/openai/codex/blob/7a0bcab5565c6d03567ea54057d93ffe0a8bcf56/codex-rs/tui/src/bottom_pane/mod.rs)
    (Apache-2.0), and Handy's
    [onboardingStore.ts](https://github.com/cjpais/handy/blob/cbde284ecdd9c157a9fea81ee7459b4967f9d840/src/components/onboarding/onboardingStore.ts)
    (MIT). Ideas only; no code was copied.
  - **The same.** From Codex, nobody can agree to a text that was not shown whole: the row is
    kept or cut whole, so no choice and no box shows without the whole sentence, tested at every
    height from 60 to 500 pixels. From Handy, one store holds what the flow remembers and every
    screen reads it.
  - **Better here.** The box can be ticked by voice and by click, so a tick kept in the HUD would
    be a second copy: after "yes, use my voice" and a click that empties the box, "show me
    something cool" would still record. With the core's one tick that cannot happen, a HUD that
    restarts loses nothing, and each click on the box brings its own `physical` flag, so a
    synthetic click never gives consent. Emptying the box needs no such flag, so consent can be
    taken back on Linux too, where no click has one. The click names the value it asks for
    instead of flipping it, so a line sent twice changes nothing more. `FirstRun` still says how
    the box looked, because a click can land on a frame the core has already moved on from (Codex
    guards its prompts against the same); only when both agree is it consent.

- Text is placed in a box with a line limit, and the renderer fits it there with an ellipsis, so
  the platform-neutral layout needs no font metrics and its snapshots match on every OS. It is
  drawn from the box's left edge and centred vertically.
- Without font metrics, a text that may wrap gets its line count from an estimate of 0.6 em
  per character (`CHAR_EM` in the layout), worked out in device-independent pixels so it does
  not change with the scale; the renderer still fits and cuts. Live heard words drop their
  start, not their end, past two estimated lines; a final line keeps its start, so a greyed
  line shows what a click would run. East Asian wide characters and emoji count as two, so
  their lines are not estimated at half their width.
- On the strip, the rows that change most often come last: controls first (the mic, approvals,
  the lease, queued jobs), then the heard words, which change as they stream, then the
  thumbnail. Streaming words therefore never move a button under the pointer, and controls
  keep the room when it is short.
- An open panel takes the room it needs on the strip before the heard words and the
  thumbnail, which show only in what it leaves: the panel is what the user asked to see, and
  placing it after them would let streaming words move its buttons. A panel cut short counts
  the rows left out (headings are not rows) and keeps its title and Close while they and that
  line fit.
- The machine chip gets its own overlay row rather than a place in the indicators row: its
  words ("spare paused: Resolve, 6 GB") need most of the column's width.
- With `hud.show_transcript` off the heard line is not drawn at all, greyed lines included;
  "that was for you" still runs a greyed line by voice.
- The live thumbnail sits in the strip, where BUILD.md puts the DWM thumbnail, at the strip's
  far end so a new thumbnail never moves the controls.
- `hud.scale` is held to 50 to 300 percent and `hud.opacity` to 20 to 100 percent in the
  layout, whatever value arrives, so a typed setting can neither hide the HUD nor push it off the
  screen. On a work area too small for the column the scale drops further until it fits. High
  contrast draws at full opacity.

## Outcome

Open.
