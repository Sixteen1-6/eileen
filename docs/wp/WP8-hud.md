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

- The protocol (#311): `eileen_hud::protocol`, the HUD's reader and writer for both line kinds. A
  blank line, one over `MAX_LINE_BYTES` without its ending, holding a second line break, not valid
  JSON throughout, of another version or of the wrong shape, or a state with more than 8 jobs or 3
  suggestions, is refused whole with an error that never quotes the line. The `hud_line` fuzz entry
  reads every input both ways and checks that an accepted line writes back to one line that reads
  the same, with a seed corpus of every `HudInput` kind, of states that ask for each kind of
  agreement, of the HUD's answer and of seven refused lines, replayed by `it::fuzz_corpus`
  (acceptance 8 still needs its 10 minute `long.yml` run).
- The draw list and the layout's first part: `eileen_hud::draw` (two layers, the overlay and the
  strip, of fills, strokes, text boxes, icons and the strip's hit areas, in physical pixels) and
  `eileen_hud::layout` (the column in each corner, scaled by DPI and `hud.scale` together, with
  the strip's mic button, state and level, the indicators row, and both themes), pinned by insta
  snapshots and checked to stay on its window and the work area at each corner, in both themes,
  at scales from 75 to 300 percent and DPI from 100 to 250 percent, on work areas down to 200
  pixels wide, where the whole column scales down to fit.
- Approvals and jobs: the strip holds every control, so it grows from the mic row with up to three
  approvals (tier stripe, summary, Deny, Allow when the user has seen all of the summary
  (Decisions), the voice hint and the countdown to the default decline from the HUD's own clock,
  which `layout` now takes) and a line that names what has no room, then "Start anyway" for each
  queued job. The overlay stacks the jobs (ordinal, name, route, status or paused, last line,
  progress, focus) after the indicators. Snapshots and the sweep cover them; no two hit areas
  overlap.
- Speech, the lease and the thumbnail: the strip adds the conversation ring around the mic,
  the lease countdown, or "You took over, I stopped" with Continue (`ContinueDesktopJobs`), what
  was heard (greyed when not addressed, with "Not for me? Click if it was" and a `RunHeardLine`
  hit when the user sees all of it, or else with the phrase that runs it; live words keep their
  newest part), and the watched window's label and 16:9 DWM thumbnail slot (`Item::Thumbnail`).
  The overlay adds who holds the input lock, Eileen's short note, what she is saying in up to three
  lines, and up to three suggestions under "Try saying". The sweep's crowded state carries all of
  them.
- The machine panel and chip (toward acceptance 11): panels sit on the strip after the other
  controls, because each has Close (`DismissPanel`), as a title row and blocks read top to bottom,
  in pages on a short work area (below). The machine panel shows the summary, what the live re-check
  let go and why, every plan row with its value, reason and whether it is automatic or the user's
  (an override over the budget in the warning colour, and "Back to automatic", which sends
  `SetSetting` with `"auto"`), the optional features, the facts, the audio endpoints and the last
  measurements. The chip is its own overlay row after the indicators, in the chip's words, and the
  strip leaves room for it. Snapshots cover views shaped like WP0's three fixture machines and a
  paused spare; tests check that every control goes back to automatic or closes, and that endpoint
  names appear only on the panel. The accessibility half of acceptance 11 waits for WP7's grammar.
- The text panels: the brain's `---hud---` part (headings, bullets, numbered items, fenced
  lines and paragraphs, at most 1,000 blocks, then "The rest was cut."), what Eileen learned and
  knows, a scenario share's preview with its redaction count, a job's changes, a settings
  proposal, an error with its fix, the about panel with each credit's licence and attribution,
  and a question from the user's own Claude session. Their only control is Close, apart from an
  error's Fix button (below); each says how to answer by voice where it asks something.
  Acceptance 10 stays open: the test against `NOTICE` and `models.toml` comes with the credits'
  generator.
- The pick panels: a confirm panel with its image and options, a contact sheet of up to nine
  numbered images in rows of three, a drafted skill's review, a route proposal and the voice picker.
  Options and images answer with `Answer` and their place, whose number each shows. A question's
  answers show all on one page, after the whole question and its image, which shrinks to 96 pixels
  at 100 percent before the panel needs pages. Where no page has room for all of them, or one does
  not show whole, the panel lists them beside their numbers and says why they are answered by voice.
  A draft has its line numbers in a column of their own, so no line can look like the next one. One
  held line by line shows each held line in the warning colour with "Approve line <n>" under it; one
  held whole has "Approve the draft" after its last line, so nobody gets to it but past every line,
  and never past 1,000 lines. A line that has hidden characters or says nothing cannot be approved
  there, and the panel says so. Untrusted text goes through `eileen_contracts::desktop::sanitize`
  first, so bidirectional controls cannot change what the user reads. A route proposal shows the
  registry's fields, a warning when the publisher is not the app's maker, and Claude's note apart,
  marked as not checked. Images are a new draw item, `Item::Image`, by blob reference.
- The first run's row: the choices on offer as buttons ("Take the tour", "Skip", "Show me
  something cool"), each sending `FirstRun` with the consent box as it shows; the box and its
  sentence from BUILD.md section 2.8 under "Show me something cool", where a click on either
  sends `ConsentOwnVoice` with the other value; a line with the phrases that make each choice by
  voice, and "yes, use my voice" while the box is empty; "Getting ready" with a bar while the
  demo's lines render, never naming what is prepared; and the reveal's question. The row is kept
  or cut whole, and the voice-rendering indicator stays off while "Getting ready" shows, since it
  would say what is being prepared.
- The intent outline (BUILD.md section 2.6, visible intent): a black and a white line side by
  side around where the next click or keystroke lands, and a label naming it above the outline,
  or below it with no room above, all inside the HUD's work area. They are on the overlay, which
  grows to hold them and takes no clicks, so the target stays clickable. The label is the target
  app's own text: it goes through `sanitize`, stays off the HUD's own boxes, and is left out when
  there is nothing in it to read. Only a target that touches the HUD's work area is outlined, so a
  rectangle an app reports far off screen never stretches the overlay.
- The accessibility table and test (toward acceptance 9): `eileen_hud::access::reach` says, for
  every `HudInput`, which phrase of BUILD.md sections 2.4 to 2.16 or which hotkey of
  `HotkeysConfig` reaches it without a mouse. The match is exhaustive, so a new input does not
  build without an answer. The test takes one sample of every input the contract's schema lists,
  pins the whole table as a snapshot, and fails on an input with no answer beyond the four known
  gaps below; a second one checks that everything the strip draws is an input the table answers
  for. Once `eileen-intent` holds the grammar, its tests can check that each phrase resolves to
  the same input.
- The HUD process's logic without windows or pipes: `eileen_hud::session` reads the core's state
  lines, keeps the frame to draw, lays it out again for the countdowns and on a new screen, offers
  it until the windows have drawn it, and turns a click on the strip into an input line with its
  `physical` flag, when the click counts (Decisions). A restarted HUD draws nothing until the core
  sends its state, then the same frame as before: the HUD half of acceptance 1's restart, which
  also needs the supervisor to start it again and the core to send its state. The `hud_line` fuzz
  entry now also draws each state it accepts on three monitors and clicks every control. It checks
  that everything stays inside its window and the work area, that no point has two things to click,
  that a settled control sends its own input, and that one which agrees to something stands beside
  every text and picture that says what (`a_click_needs_everything_that_it_agrees_to`).
- An error's Fix button (toward acceptance 9): `HudPanel::Error` has the error's `id`, and the
  panel says `Say "fix it" to run the fix.`, then shows a button with the fix's label (or "Fix"
  when the label shows nothing) that sends `HudInput::Fix` with that id. Where the user does not
  see all of the error and of the label, there is no button, and the line with the phrase says why.
- Route proposals and voices by click (toward acceptances 5 and 9): a route proposal has an Accept
  button that sends `HudInput::AcceptRoute` with the proposal's id. The panel says who vouches for
  the route and what Accept does (Decisions). The button comes after every field, and only when the
  user sees each of them whole and accepting can do what the panel says (Decisions), but before
  Claude's note, so the note never stands between the user and the decision. Each voice is a button
  that sends `Answer` with the picker's id and the voice's place.
- The common settings panel (the HUD half of acceptance 4): `HudPanel::CommonSettings` shows the
  HUD's size, its opacity, its corner and whether it shows what was heard, each as a set of choices
  read from `HudState.layout`. The value now is in the accent colour and takes no click; any other
  sends `SetSetting` with the key and that value through the normal settings flow, so "undo that"
  takes it back, and the panel says so. The size comes first, so it is on the first page, and on a
  strip without room even for that the HUD is drawn at a smaller size on offer while the panel is
  open (Decisions). The accessibility table names a phrase per key and value, and any other key or
  value is a gap, so a new control fails its test until it has one. Still to come from other
  packages: the core opening the panel, from the tray or a phrase, and turning `SetSetting` into a
  proposal (WP1 and WP7).
- Back and "Save a test", the last of acceptance 1's layout: one row of the strip, after the open
  panel and before what was heard. Back is on its left half and sends `HudInput::Back` with the call
  of the `Show` it goes back from; "Save a test" is on its right half and sends `SaveScenario` with
  the request's turn. Each shows only while `Indicators` offers it (`go_back`, `save_test`), and a
  state line without the two fields offers neither. Neither button moves when the other comes or
  goes, and the row neither moves nor crowds out a control but the heard line
  (`back_and_save_neither_move_nor_crowd_out_a_control_but_the_heard_line`). Still to come from the
  core: offering the two, and doing what a click asks.
- The bar of the bypass mode (BUILD.md section 2.20): the row right after the mic, with the time
  left, what the mode is on for, how many calls it let through, and "Ask me again", which sends
  `HudInput::EndBypass`. It shows while the core sends `Indicators.bypass`, and a state line without
  that field shows none. Every screen keeps room for it beside the mic, whatever else is on the
  strip (`every_screen_has_room_for_the_bar`). While the HUD hides, as for a film,
  `eileen_hud::layout::while_hidden` lays out the bar by itself, and `Session::shows` tells whoever
  holds the windows whether there is anything to show. The `hud_line` fuzz entry now also draws each
  state as it is while the HUD hides, and checks that the bar is there when the mode is on, only
  then, and that nothing else stays. Still to come from the core: holding the mode, counting those
  calls, and ending the mode at a click. From other packages: the click that turns the mode on, the
  phrase "ask me again", and the menu bar or tray icon.
- The list of what the bypass mode let through (`HudPanel::Bypassed`), which a click on the bar's
  count asks for (`HudInput::ShowBypassed`). It has every call that would have asked or been
  refused, the newest first: what it did, which of the two Eileen would have done, how long ago and
  whose it was, beside the stripe of its tier. While the mode is on, each thing that it is on for
  comes first, with its own time. The list can stay or be opened once the mode has ended, and it
  counts the older calls that the state line had no room for. Still to come from the core: the panel
  itself, from the rows of the approvals table that the mode wrote, at a click or at "what did you
  let through".
- Pages (toward acceptances 9 and 10): a panel with no room for all of its blocks shows them in
  pages, with "Back", "Page 2 of 5" and "Next" under them (`eileen_hud::pages`, Decisions), and so
  does an approval whose summary takes more than 24 lines, or more than the strip has room for. So
  an approval, a draft, a question or a route that is longer than the screen can be answered at a
  click, and the about panel shows every credit it is given. At most 20,000 characters of a text are
  read. The `hud_line` fuzz entry goes from page to page with "Next", up to six of them, and checks
  that a control which agrees to something comes after everything that says what. "Next page" and
  "previous page" turn them too, once the core passes them on (Surprises, Decisions).
- The question the layout asks the engine that draws the text, how many lines a text takes
  (`eileen_hud::text::TextMeasure`), and every text that may wrap moved over to it (Decisions).
  The renderer has to answer it, and to draw a text as `eileen_hud::draw::Text` says.
- The HUD process's loop (`eileen_hud::process`): it reads the core's state lines from one pipe,
  draws each new frame on any `HudSurface`, waits for the next event or for the next step of a
  countdown, and writes the clicks that count to another pipe, and which ways the pages of a long
  text turn. It answers each state that has a number once it shows it (Decisions). While an app has
  the screen, it leaves only the bypass mode's bar there, or takes the windows off it. A monitor
  that changed gets the frame again even when it stays the same, because the system may have moved
  the windows. When something else moved one, all that shows counts as new too, because a click
  finds its button by the place that the frame gave it. While a frame cannot be drawn, the bypass
  mode's bar shows without the rest, or the windows go when that mode is off, and the frame is tried
  again each second. After five failures in a row, each a second or more after the last, the process
  ends, so that the core starts another. A frame that the surface has no way to draw does not count,
  since another process could not draw it either, but a bar that it cannot draw does. The process
  also ends once the core has closed one of the pipes, since the buttons of a HUD that the core does
  not hear do nothing, and it does so when its windows hang too (Decisions). A click that only stops
  something, as one that mutes does, counts by where its button was when the click was made, however
  late the HUD hears of it. The loop is tested on a surface that a test plays, also with what the
  core, the user and the windows do in a random order. On a Mac the binary runs it in the windows of
  `eileen-hud-mac` ([WP13-macos.md](WP13-macos.md), "The HUD's program on a Mac"); elsewhere it says
  that it is not built yet.

## Surprises

- WP0's provisional `HudSurface::draw(&DrawList)` could not carry the layout's frame. Its
  `DrawList` held fills, one-line texts at a point and images: no layers for the overlay and the
  strip, no strokes, icons, text boxes or hit areas. The crate table also let `eileen-hud` depend on
  `eileen-hud-win` but not on `eileen-platform`, whose trait it drives. The amendment
  [2026-12-25-mac-hud.md](../revisions/2026-12-25-mac-hud.md) replaced both (Decisions, "A surface
  shows and waits").

- BUILD.md section 3.3.6 lists the inputs the core ignores unless physical: approvals, mute
  changes, heard lines, draft and line approvals, accepted route proposals, "start it anyway" and
  first-run consent. It leaves out `ContinueDesktopJobs`, which lifts the pause after the user took
  over, and `Answer` and `Fix`, which agree to something as an approval does. The HUD sends the
  `physical` flag with every input either way; whether the core should require it for those three
  is for the owner. It listed the click that mutes too, which can only stop the microphone. Since
  the amendment [2026-12-25-mac-hud.md](../revisions/2026-12-25-mac-hud.md) the core takes that one
  without the flag, as it takes the Linux tray's mute item, so the HUD's mic button mutes on Linux
  and on a Mac too, where no click counts as physical.

- No surface draws a picture (`Item::Image`) yet, and one that a surface cannot draw hides all of
  the HUD but the bypass mode's bar, because the picture of a question is part of what a click on it
  agrees to. Nothing sends one yet either. Before the core sends the first, the layout has to ask
  the surface which pictures it can show, as it asks how many lines a text takes, and say in the
  picture's place that it is missing, without the click. A live thumbnail that cannot show leaves
  its box empty instead: no click agrees to anything by it.

- `HudInput` has no way to answer a settings proposal's `ProposalId` by click, so the panel
  says "Say yes to apply it.", and a Claude session's question has no option to click, so it
  says "Answer by voice."

- `HudPanel::VoicePicker` carries a sample of each voice, but no `HudInput` plays one, so the
  picker shows names only. Playing a sample needs an input for it, or the core plays each one as
  the picker opens, as section 2.8's "each with a one-line sample" may mean.

- The reveal's three answers (keep it, pick another voice, back to the default) have no `HudInput`,
  so the reveal is answered by voice.

- BUILD.md section 2.5 has one phrase to accept a route proposal, "add that server", also for the
  two kinds that are no server: links that open an app and a link to its scripting guide. The panel
  shows that phrase for all three; a better one for those two is an `intent` amendment.

- `DraftReview.held_lines` does not say where line numbers start or how lines are split; the HUD
  counts from 1 over `str::lines` (a lone carriage return or U+2028 does not start a line), as
  `ApproveSkillLine` does, and the core and `eileen-learn` must count the same way. It also gives
  no flag for a draft held whole, so the HUD reads an empty `held_lines` that way.

- The layout knows only the monitor the HUD is on, so a target on another monitor, or on the
  taskbar outside the work area, is not outlined, though BUILD.md section 2.6 asks for the
  outline on any window the user can see. Clicky puts a click-through window on every screen
  ([OverlayWindow.swift](https://github.com/farzaa/clicky/blob/e71105ce091d71dff4d89cf5d8d37ea1df460961/leanring-buddy/OverlayWindow.swift)),
  which would do it here too, and would keep the overlay from growing over the HUD's own monitor.
  BUILD.md section 2.9 gives the HUD two windows, so a window for the outline comes with an
  amendment, before the HUD process is built.

- Four clicks have no phrase in BUILD.md and no hotkey: a panel's Close (`DismissPanel`),
  "Approve line" (`ApproveSkillLine`), "Approve the draft" (`ApproveDraft`) and emptying the
  first run's consent box (`ConsentOwnVoice` with `ticked: false`). BUILD.md says only that the
  user approves a draft on the HUD, and gives "yes, use my voice" to tick the box but nothing to
  empty it, though taking consent back should be as easy as giving it. Which phrase or hotkey
  should reach them is for the owner. Separately, `hotkeys.approve`, `hotkeys.deny` and
  `hotkeys.hands_off` are unbound by default, so an approval shown only on the HUD (other audio
  playing, the mic in use, a command that runs code) needs a mouse until the user binds the
  approve chord; the table counts the hotkey as a way in.

- Two phrases say less than the click they stand for. "Start it anyway" names no job
  (`CoreCommand::StartAnyway`), while each queued job has a button of its own, so with several
  queued for memory the phrase reaches one and the others need the mouse. "Back to automatic"
  alone sets every fitted setting back (BUILD.md section 2.16), so a user who means one row of the
  machine panel has to name the setting. "Cancel <job>" names its job, and "start <job> anyway"
  could do the same; that is an `intent` amendment for WP7's grammar.

- A click can cross a state on its way to the core: the core sends at most ten states a second
  (BUILD.md section 2.9), so for a tenth of a second the HUD can show what the core has already
  moved on from. An input that names what it acts on is safe, because the core ignores an id it no
  longer has. `ApproveSkillLine`, `ApproveDraft`, `DismissPanel` and `ContinueDesktopJobs` act on
  what is open when they arrive, so a panel that changed in that tenth of a second takes a click
  meant for the one before it. The amendment that pins the `hud` module should number the state
  lines and have each click bring the number of the one it was made on, so the core can drop such a
  click.

- The core cannot see whether the bypass mode's bar is on the screen. BUILD.md section 2.20 ends the
  mode 10 s after the last thing that shows it has closed or ended, and for the HUD that is its
  process. So the process ends when its windows cannot draw even the bar, instead of going on
  without it. A state line that it cannot read is the other case: the last state's bar stays, but a
  mode that began with that line shows nowhere. Mesh has the other computer answer with what it
  shows (`eileen_contracts::mesh::ModeNow`), and the HUD could do the same once the core holds the
  mode.

- Nobody says "next page" to the HUD yet. It turns a page for each `Indicators.turned`, and tells
  the core in `HudInput::Pages` which ways its pages turn. The phrases are for WP7's grammar. While
  a page turns either way, the core has to pass them on with the time at which the user began to say
  them, or say that this is the last page or the first.

- Where no click counts as physical, as on Linux, "Next" does not turn the pages of an approval or
  of a panel that a click could agree to, because the session does not know that nobody can click
  there. The user reads on by voice, or whoever runs [`eileen_hud::session`] tells it that no click
  agrees to anything there. Every other panel turns at any click.

- Only a click goes through the HUD. "Yes, send" and the approve hotkey still answer an approval
  that the user has not read to its last page, and BUILD.md section 2.12 leaves a command that
  Eileen cannot parse to the HUD so that the user reads it there. The core does not know which pages
  were on the screen, so the HUD would have to say when the last one was. The core builds each
  summary, so the amendment that pins the `hud` module should give one a longest length: 20,000
  characters can be read in pages, and 200 ASCII characters without a line break show at once at
  every scale, even in a font whose letters are all as wide as it is high
  (`any_two_hundred_ascii_characters_can_be_allowed_at_every_scale`). A longer command could be
  declined with that reason, so the worker writes it as a script or in parts. The core could also
  take the unseen characters that nothing beside them needs out of a call before it asks, so that
  the user can allow it. What passes here all the same is data spread thinly through a text of emoji
  or of a script that needs such characters, or written in plain spaces and tabs.

- BUILD.md section 6.10 asks for settings "including the engine per voice and the brain
  backends". The settings panel shows only what `HudState.layout` holds: which engines each voice
  may use (installed, fast enough to talk live) and which brain backends are on offer come from
  the core, so they need a field of their own before the panel can show them. `hud.suggestions`
  is a HUD setting too, but `HudLayout` does not carry it, and `HudConfig` has no key for high
  contrast, so neither is on the panel.

## Decisions

- The intent outline is drawn on the overlay, one of BUILD.md's two windows, so the overlay's
  bounds grow from the column to cover the target and its label, inside the work area, and can
  reach over the strip. The strip's window stays above the overlay's, so the outline never covers a
  control. The label is the target app's own words. An app could name a button "Allow" to have it
  drawn over the real one, or "Not recording" to have it cover the recording icon: so the label is
  never placed over the strip or the overlay's own boxes
  (`the_label_never_lies_over_the_hud_s_own_boxes`), and it is white on black, which no button is.
- The outline is two lines, one black and one white, and never fainter than 70 percent.
  - **Read.** browser-use's
    [highlight.py](https://github.com/browser-use/browser-use/blob/68dd14f0b5203a086dac0f50acee6b3322e4bd7f/browser_use/repl/highlight.py),
    Clicky's `OverlayWindow.swift` and Peekaboo's
    [TargetWindowVisibilityEvaluator.swift](https://github.com/steipete/Peekaboo/blob/c28217dbb4e7b259deee1d75f9e9dbf36a564a84/Core/PeekabooVisualizer/Sources/PeekabooVisualizer/Renderer/TargetWindowVisibilityEvaluator.swift)
    (all MIT), UI-TARS's
    [ScreenMarker.ts](https://github.com/bytedance/UI-TARS-desktop/blob/3ac2cb8d946d78d5ff92ad17b318eaafa18c178c/apps/ui-tars/src/main/window/ScreenMarker.ts)
    and
    [setOfMarks.ts](https://github.com/bytedance/UI-TARS-desktop/blob/3ac2cb8d946d78d5ff92ad17b318eaafa18c178c/apps/ui-tars/src/main/shared/setOfMarks.ts)
    (Apache-2.0), and WCAG 2.2's technique
    [C40](https://www.w3.org/WAI/WCAG22/Techniques/css/C40) for a focus indicator. Ideas only; no
    code was copied.
  - **The same.** One target at a time, a rectangle outside the page or app so nothing in it
    changes, click-through, left out of screenshots (browser-use, UI-TARS), and a label beside
    the target (Clicky).
  - **Better here.** Each of them draws its mark in one colour (orange in browser-use, blue in
    Clicky, red in UI-TARS, Peekaboo's own accent), and one colour is lost on a background like
    it: a line in the HUD's accent alone comes down to 1.0:1. Of a black and a white line, the
    better never has less than 4.6:1, 4.1:1 at the default opacity of 90 percent and 3.1:1 at 70,
    the least the overlay is drawn at while an outline shows
    (`one_line_of_the_outline_stands_out_from_any_background`). Clicky's label can run off the
    screen's edge; here it stays on the work area. browser-use marks what an action reached; here
    the outline and its label come before the action, while the user can still say "no, the other
    one".
  - **For the desktop server.** Peekaboo anchors no mark to a window that another window of
    its app covers, so an intent is only for a target the user can see (BUILD.md section 2.6). The
    HUD cannot check that: it gets a rectangle.

- How each click is reached without a mouse is one table in code, `access::reach`.
  - **Read.** Codex's shortcut settings
    ([picker.rs](https://github.com/openai/codex/blob/7a0bcab5565c6d03567ea54057d93ffe0a8bcf56/codex-rs/tui/src/keymap_setup/picker.rs)
    and the tests of
    [keymap_setup.rs](https://github.com/openai/codex/blob/7a0bcab5565c6d03567ea54057d93ffe0a8bcf56/codex-rs/tui/src/keymap_setup.rs),
    Apache-2.0) and AccessKit's
    [Action](https://github.com/AccessKit/accesskit/blob/e3d1bcfb7e71853f182666d8bd9d8c4cdc0bad63/accesskit/src/lib.rs)
    (MIT or Apache-2.0). Ideas only; no code was copied.
  - **The same.** Codex keeps one catalogue of actions, a test that every action in it can be
    bound, and a tab that lists the actions without a key, so a gap is seen instead of guessed.
  - **Better here.** Codex's catalogue is a list, so an action nobody added to it is missed. Here
    the compiler asks about every input, and the test's samples are held to the contract's schema,
    so neither the table nor the test can leave one out
    (`every_kind_of_input_the_contract_defines_has_a_sample`).
  - **Later.** AccessKit gives each control a name and the actions it takes, and reports them to
    the screen readers of Windows, macOS and Linux. BUILD.md plans that for v0.2; the table's
    phrases are then the controls' names.
- The mic button asks to mute (`HudInput::Mute`) or to end the mute it shows (`HudInput::Unmute`,
  with that mute's number), and never flips the mic.
  - **Read.** BUILD.md section 2.9's rule for the tray and the mute key, whose press names the mute
    it saw, and i3status-rust's sound block, which does it both ways: its
    [PulseAudio driver](https://github.com/greshake/i3status-rust/blob/63e07dc2d3e65999cd8899119dd2136957b739df/src/blocks/sound/pulseaudio.rs)
    sends the opposite of what the bar showed and its
    [ALSA driver](https://github.com/greshake/i3status-rust/blob/63e07dc2d3e65999cd8899119dd2136957b739df/src/blocks/sound/alsa.rs)
    sends a flip (GPL-3.0). Ideas only; no code was copied.
  - **The same.** Like the PulseAudio driver, the click carries the opposite of what the button
    showed. Like a press of the mute key, it names the mute it saw, `MuteMark::epoch`, and the core
    decides whether that one still holds.
  - **Better here.** Someone who says "mute", sees nothing yet and clicks the mic would have
    opened it again with a flip: the core takes the spoken mute first, then the click. A click on
    the PulseAudio driver's bar opens it too when it was opened and muted again since the bar was
    drawn. Here a mute sent late or twice changes nothing more, and an unmute ends one mute only,
    once. The button lets the mic listen only when it shows "Muted", which the core reports before
    anything else about the mic (`eileen-core`'s `mic_state`); in every other state, also while
    speech loads or restarts, a click mutes. Nothing is captured while muted, so the accessibility
    table now says that the mute key alone, and no phrase, ends it.
  - **In the core.** A click that mutes counts whoever made it, as one on the tray's icon does. One
    on "Muted" counts only from the user's own hand, and ends only the mute that it names
    (`a_click_on_muted_ends_that_mute_only_when_a_hand_made_it`). When that mute is over it changes
    nothing, where a press of the mute key would mute: the button said that the microphone was off,
    so nobody clicked it to turn it off (`a_click_on_a_mute_that_is_over_changes_nothing`). The
    simulator's invariant 9 holds the core to all three.
- A click counts only on what the user had time to see. One that allows, answers, starts, changes
  or closes something needs a control that has been on screen in the same place, with the same
  meaning, for half a second, or for the system's double-click time when that is longer, and no
  other click within that time. Letting the mic listen again needs a "Muted" that has shown for a
  second, and ends that mute only; any other click on the mic mutes.
  - **Read.** Chromium's
    [input_event_activation_protector.cc](https://github.com/chromium/chromium/blob/141.0.7390.122/ui/views/input_event_activation_protector.cc)
    (BSD-3-Clause), Codex's
    [activation_key_guard.rs](https://github.com/openai/codex/blob/7a0bcab5565c6d03567ea54057d93ffe0a8bcf56/codex-rs/tui/src/activation_key_guard.rs)
    (Apache-2.0), Handy's
    [notices.rs](https://github.com/cjpais/handy/blob/cbde284ecdd9c157a9fea81ee7459b4967f9d840/src-tauri/src/notices.rs)
    (MIT), and Eileen's own tray (`eileen_platform::shell_component`). Ideas only; no code was
    copied.
  - **The same.** Chromium drops a click that comes within the double-click time after a prompt
    shows or its window moves, and one that follows another click within it, and it judges a click
    by the event's own time. Codex holds back a key still pressed when a view opens. From Handy, an
    answer goes to the notice the user saw, not to a newer one that took its place. From the tray,
    what shows counts from when it was drawn, a drawing that failed is offered again and leaves
    nothing that counts as seen, a mute that follows another is a new one, and a click that may not
    unmute mutes.
  - **Better here.** Chromium starts one wait for the whole prompt and holds back every button in
    it. Here each control has its own: a countdown or a level meter starts nothing again, and a
    button that moved or changed its meaning does. The meaning is more than the input a click
    sends: an answer to a panel says only its id and a place in it, so new words in the panel make
    it a new control, also before they are drawn. What only stops or takes something back (mute,
    pause, emptying the consent box) is never held back, so clicking the mic again and again ends
    with it muted. A program's clicks do not hold back the user's. The windows draw inside
    `Session::draw`, so no newer state can come between the frame they drew and the one clicks are
    judged by. Two tests play every order of three steps (states and lines the HUD cannot read,
    drawn, not drawn yet or failed to draw, and clicks by hand and by a program: 46,656 orders) and
    of five mutes and clicks on the mic (32,768) against the same rules written over the whole
    history (`session::tests::every_order`).
  - **Later.** When the last question is answered the strip shrinks, so the second click of a
    double click would land on the app beneath it. `eileen-hud-win` should keep the strip's old
    bounds for the double-click time after a click.
- Back shows only while the window Eileen brought forward is still in front, and names the `Show`
  that it goes back from; "Save a test" names the request that it saves. The state's `v` goes to 3
  when the core first offers either.
  - **Read.** Peekaboo's
    [ForegroundModifierClickExecutor.swift](https://github.com/steipete/Peekaboo/blob/c28217dbb4e7b259deee1d75f9e9dbf36a564a84/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/UI/ForegroundModifierClickExecutor.swift)
    (MIT), i3's
    [workspace.c](https://github.com/i3/i3/blob/8a97b0feaf1aefc1a3a9828c29df8d540344f741/src/workspace.c)
    (BSD-3-Clause), Talon's community commands
    ([windows_and_tabs_win.py](https://github.com/talonhub/community/blob/9ee6baaa4c9f7ecb5d2764be08e3d0177de159cd/core/windows_and_tabs/windows_and_tabs_win.py),
    MIT) and Handy's
    [history.rs](https://github.com/cjpais/handy/blob/cbde284ecdd9c157a9fea81ee7459b4967f9d840/src-tauri/src/managers/history.rs)
    (MIT). Ideas only; no code was copied.
  - **The same.** Peekaboo gives the front back to the window that had it only while the window it
    raised still has it: someone who has moved on by then is left where they are. Handy's save
    button names the dictation it saves.
  - **Better here.** Sent twice, i3's "back and forth" and Talon's "focus last" end where they
    began; Back goes one way, so asking twice, by voice and by click say, leaves the user where they
    were before. It names the `Show` by its call, under which the journal keeps the window to go
    back to, so a click aimed at one window never takes back the next
    (`a_click_on_back_never_takes_back_a_later_show`). Handy flips an entry's saved mark, so a
    double click saves it and lets it go again. Here the second click is held back, and a later one
    on the same request names one that is saved already, which the core ignores. A click aimed at
    one request does not save the next
    (`save_a_test_names_the_request_aimed_at_and_a_double_click_saves_once`).
- The settings panel offers a few values of each setting, one click each, and no button that goes
  a step up or down. The panel moves and changes size with the HUD, so a "Larger" button would
  leave the pointer behind with each click, and clicks in a row count as one
  (`a_double_click_on_a_setting_changes_one`); the mic button can come under the pointer too, and
  then the second click mutes, as any click there does. Voice reaches every value between. While the
  panel is open the HUD stays at 85 percent opacity or more, as whenever it asks something, because
  a faint panel would hide the way back; it says so at every opacity, so a click on one moves no
  other (`a_click_on_an_opacity_moves_nothing_and_the_panel_says_when_it_will_show`). BUILD.md
  section 1's E14 gives the corner and "make it smaller" as examples of what to say; the phrases
  for a size in percent, the opacity and what Eileen hears are the accessibility table's own, for
  WP7's grammar to take or the brain to understand.
  - **Read.** Codex's settings panel
    ([render.rs](https://github.com/openai/codex/blob/7a0bcab5565c6d03567ea54057d93ffe0a8bcf56/codex-rs/tui/src/config_panel/render.rs),
    [toggle.rs](https://github.com/openai/codex/blob/7a0bcab5565c6d03567ea54057d93ffe0a8bcf56/codex-rs/tui/src/config_panel/toggle.rs),
    Apache-2.0) and Handy's settings for its overlay and its microphone
    ([ShowOverlay.tsx](https://github.com/cjpais/handy/blob/cbde284ecdd9c157a9fea81ee7459b4967f9d840/src/components/settings/ShowOverlay.tsx),
    [MicrophoneSelector.tsx](https://github.com/cjpais/handy/blob/cbde284ecdd9c157a9fea81ee7459b4967f9d840/src/components/settings/MicrophoneSelector.tsx),
    MIT). Ideas only; no code was copied.
  - **The same.** Codex offers a number as five values too. The value now is marked, a change
    applies at once, and what is sent is the new value, never a flip or a step.
  - **Better here.** Both open a list for each setting; here every choice shows, one click away.
    Handy can only reset a setting, such as the microphone, to its default, and neither of Codex's
    files has a way to take a change back; here "undo that" brings back the value before, and so
    does a click. A size could take that click away: at 200 percent three open approvals can leave
    the panel no room, and the sizes would be gone. So a page of the panel comes before the other
    questions (below), and when there is no room for one at the size that is set, the HUD is drawn
    at the next smaller one on offer that has it, and says so ("Size: 200 percent, once there is
    room"). On seven common screens the sizes then show at every size, whatever waits beside them,
    and on a lower one either every size on offer shows them or none can
    (`every_size_on_offer_shows_the_sizes_or_none_can`).
- A question's options, a contact sheet's images and the voices are numbered, so nobody has to
  count to say "the second one". What the user picks is a place in a list with an id.
  - **Read.** Talon's community commands
    ([microphone_selection.py](https://github.com/talonhub/community/blob/9ee6baaa4c9f7ecb5d2764be08e3d0177de159cd/plugin/microphone_selection/microphone_selection.py),
    [homophones.py](https://github.com/talonhub/community/blob/9ee6baaa4c9f7ecb5d2764be08e3d0177de159cd/core/homophones/homophones.py),
    MIT) and Codex's
    [list_selection_view.rs](https://github.com/openai/codex/blob/7a0bcab5565c6d03567ea54057d93ffe0a8bcf56/codex-rs/tui/src/bottom_pane/list_selection_view.rs)
    (Apache-2.0). Ideas only; no code was copied.
  - **The same.** Each row shows its number, counted from 1. Talon takes the number by voice
    ("microphone pick 2") or by key, Codex by key.
  - **Better here.** Talon lists the microphones again when a number is picked, so one plugged in
    meanwhile moves the numbers under the user; here the answer names the list it was read from,
    and a click counts only while that list has not changed (`eileen_hud::session`). Codex numbers
    only the first nine rows, because it picks by one digit; here every row has its number. The
    number has a column of its own, so a row with a line break in it cannot pass for two
    (`no_line_of_a_row_to_pick_from_passes_for_another_row`).
- A route proposal says who vouches for it, and first, when that is so, that this is not the app's
  maker; then what the route is, and what Accept does. The three kinds of route differ in that
  (BUILD.md section 2.5): a server is added, and links to an app are allowed, after one more
  approval, while a link to an app's scripting interface is stored at once, so there the click is
  the approval. The panel gains the proposal's `kind` for it, and `HudInput::AcceptRoute` is one of
  the inputs that count only from the user's own hand.
  - **Read.** Goose's
    [ExtensionInstallModal.tsx](https://github.com/block/goose/blob/250d77def390b48065d22aa8841e1404361b69d8/ui/desktop/src/components/ExtensionInstallModal.tsx)
    (Apache-2.0), VS Code's
    [mcpRegistry.ts](https://github.com/microsoft/vscode/blob/37fc5ba5256bac94e4b5be1c9a0d8c2d7d1e9d6d/src/vs/workbench/contrib/mcp/common/mcpRegistry.ts)
    (MIT) and the pairs of a name and a value in Ledger's `nbgl_use_case.c` (below, with the texts a
    click agrees to). Ideas only; no code was copied.
  - **The same.** Like Goose, the panel shows what would be installed and from where, and marks
    what nobody vouches for. Like Ledger, it shows each value apart from the name it has for it.
  - **Better here.** Goose asks about an extension by a name that its link chose, and VS Code about
    a server by its label, with a link to where it is defined or the extension it came with; neither
    says who published it. Here the publisher is the namespace the registry checked, a route without
    a registry entry names none, and the warning comes before the name. Goose writes the extension's
    name and its address into one text, so a name with a line break in it can add an address of its
    own above the real one. Here what Eileen says takes the whole width, every field stands beside
    its name, and Claude's note is set off by a bar
    (`what_eileen_says_about_a_route_stands_apart_from_what_its_fields_say`). Accept is there only
    when the user sees every field whole, the registry's longest server name of 200 characters
    included (`a_route_can_be_accepted_only_when_the_user_sees_every_field_whole`). A server without
    a package has none, because Eileen would refuse it after the click, and neither does a link such
    as `https://maker.example@evil.example`, which opens `evil.example`
    (`a_link_that_reads_as_another_site_cannot_be_accepted`).
- Each error has an id, which its Fix button sends back.
  - **Read.** Handy's
    [notices.rs](https://github.com/cjpais/handy/blob/cbde284ecdd9c157a9fea81ee7459b4967f9d840/src-tauri/src/notices.rs)
    and
    [notices.ts](https://github.com/cjpais/handy/blob/cbde284ecdd9c157a9fea81ee7459b4967f9d840/src/lib/notices.ts)
    (MIT). Ideas only; no code was copied.
  - **The same.** What the user answers names the error they saw, so a newer one that took its
    place is left alone.
  - **Better here.** Handy names a notice by its kind, so a second failure of the same kind is
    dismissed unseen; an id tells the two apart, for Close as well (`eileen_hud::session`). Handy's
    notices explain what to do. Here one click, or "fix it", does it.
- A state line the HUD cannot read leaves the last state on the strip, and the mic's row says
  "Display out of date" until a line it can read comes.
  - **Read.** i3bar's
    [child.c](https://github.com/i3/i3/blob/8a97b0feaf1aefc1a3a9828c29df8d540344f741/i3bar/src/child.c)
    (BSD-3-Clause). Ideas only; no code was copied.
  - **The same.** i3bar says on the bar itself that it could not read its input.
  - **Better here.** i3bar puts the error in place of the whole status line. Here the open
    questions stay, because the core still waits for their answers, and a click on one counts,
    because it names its question. What may be wrong and dangerous goes: the mic can be on by the
    time the strip still says "Muted", so until the strip knows, a click on the mic mutes. A click
    that does not name all it acts on, such as an answer to a panel, waits for a state the HUD can
    read (`while_out_of_date_only_a_click_that_names_all_it_acts_on_counts`).
- A click agrees only to what the user has seen all of. "Allow", an answer to a question, a voice to
  pick, a route's Accept, an error's Fix button, "Approve line", "Approve the draft", the consent
  box and the click that runs a greyed line are there only when every text that says what they do
  shows whole, or did on the pages before, with the picture that a question asks about, without
  hidden characters and not too faint to read. Where one is missing, the strip says why, and the
  user can still deny or answer by voice.
  - **Read.** Codex's
    [list_selection_view.rs](https://github.com/openai/codex/blob/7a0bcab5565c6d03567ea54057d93ffe0a8bcf56/codex-rs/tui/src/bottom_pane/list_selection_view.rs),
    Gemini CLI's
    [ToolConfirmationMessage.tsx](https://github.com/google-gemini/gemini-cli/blob/65067659da4db7a7f354379b7aa118b3cf2b749a/packages/cli/src/ui/components/messages/ToolConfirmationMessage.tsx),
    [MaxSizedBox.tsx](https://github.com/google-gemini/gemini-cli/blob/65067659da4db7a7f354379b7aa118b3cf2b749a/packages/cli/src/ui/components/shared/MaxSizedBox.tsx)
    and
    [textUtils.ts](https://github.com/google-gemini/gemini-cli/blob/65067659da4db7a7f354379b7aa118b3cf2b749a/packages/cli/src/ui/utils/textUtils.ts)
    (all Apache-2.0); two devices whose small screen is the last check before a payment, Trezor's
    [layouts](https://github.com/trezor/trezor-firmware/blob/39182c9e6f4ae693a6cf82c84a7da881df94af09/core/src/trezor/ui/layouts/bolt/__init__.py)
    (GPL-3.0) and Ledger's
    [nbgl_use_case.c](https://github.com/LedgerHQ/ledger-secure-sdk/blob/a4e2abd33bebc6c7344f96c51f8b66368c4d2233/lib_nbgl/src/nbgl_use_case.c)
    (Apache-2.0); and VS Code's
    [strings.ts](https://github.com/microsoft/vscode/blob/318fc67206a84e1fa2851e8ae97cb1fbc40890c9/src/vs/base/common/strings.ts)
    and
    [unicodeTextModelHighlighter.ts](https://github.com/microsoft/vscode/blob/318fc67206a84e1fa2851e8ae97cb1fbc40890c9/src/vs/editor/common/services/unicodeTextModelHighlighter.ts)
    (MIT); and for lines that run out of their box, Flutter's
    [paragraph.dart](https://github.com/flutter/flutter/blob/3.24.0/packages/flutter/lib/src/rendering/paragraph.dart)
    (BSD-3-Clause) and ICU's rules for what is one letter,
    [char.txt](https://github.com/unicode-org/icu/blob/release-74-2/icu4c/source/data/brkitr/rules/char.txt)
    (Unicode-3.0). Ideas only; no code was copied.
  - **The same.** Before Codex archives or deletes a session it takes no answer but cancel until the
    warning and both choices fit the window. Ledger refuses a value whose end its screen could
    never show before the review starts. VS Code marks the characters in a file that draw nothing,
    even a single one in a word with ASCII letters. To Flutter a text is cut when it has too many
    lines and also when one of them is too wide. So it is here: no engine ends a line inside a
    letter, any number of joined emoji or of Korean first consonants are one letter, and the box
    would cut off its end without an ellipsis
    (`a_word_that_runs_out_of_its_line_can_be_denied_but_not_allowed`).
  - **Better here.** To run a command, Codex and Gemini CLI say how many lines they hide and take a
    yes all the same, and Trezor signs a message nobody read to its end after a longer press. Here
    every click that agrees to someone's words keeps the rule. A thousand line breaks or three
    thousand spaces before the last word hide nothing: the button comes after the page that has the
    word, and until then the row says why ("Read on to allow", or "Too long to show" where nobody
    can). The place of a missing "Allow" stays empty, so a click meant for it never denies
    (`a_click_meant_for_allow_never_denies`). Gemini CLI takes zero-width and direction characters
    out of a tool's arguments and says nothing of it. Here a text that has something nobody sees
    loses its button and says so ("Hidden characters"): a package whose name has a zero-width joiner
    in it is another package. `nothing_that_the_hud_leaves_out_of_a_text_goes_unnoticed` holds that
    for every character that `sanitize` takes out. Emoji and several scripts need joiners, selectors
    and direction marks, so these pass beside a character that can need one, up to two in a row. VS
    Code passes over any number of them in a word without ASCII letters, and a row of them can spell
    out anything.
  - **Not covered.** An image on a contact sheet can be picked beside a cut label, because the image
    is the answer, and "Start anyway" and "Continue" can be clicked beside a cut name, because the
    user asked for that job. The other way round, a text with the flag of England, Scotland or Wales
    cannot be agreed to: those flags are written in the tag characters that can hide a message.
  - **Later.** Gemini CLI also warns of a link whose host has letters from outside ASCII, which can
    look like another host; the core could say so in a summary.
- The strip gives its room to what waits for the user in one order, so that nothing of it is left
  out without a word and a question that takes a while to read holds nothing else up. First comes
  one question that can be read to its end and allowed, if only from page to page, then a line that
  names what has no room ("2 more approvals waiting", "No room for 1 approval and a panel"), then
  four lines of the question. Next comes what else can be answered beside it: Continue, the open
  panel with its title and Close, a page of it with all of a question's answers, and every other
  question of up to four lines, and after these the first run's row. What is left makes reading
  easier: pages of eight lines, the first question whole, the starts of the long ones after it,
  which wait for their turn, those whole, and pages of up to 24 lines
  (`the_room_goes_to_what_waits_in_one_order`). So wherever a question's start fits, it can be read
  to its end and allowed
  (`a_question_shows_whole_wherever_it_fits_and_can_be_allowed_wherever_its_start_does`), and at
  every size of the HUD on six common screens, all that waits shows or is named
  (`what_waits_shows_or_is_named_at_every_size_of_the_hud`). "Start anyway" takes only what is left
  and is not named: a queued job waits for memory, not for the user, and starts by itself once there
  is enough.
  - **Read.** Codex's
    [approval_overlay.rs](https://github.com/openai/codex/blob/7a0bcab5565c6d03567ea54057d93ffe0a8bcf56/codex-rs/tui/src/bottom_pane/approval_overlay.rs)
    and Gemini CLI's
    [ToolConfirmationQueue.tsx](https://github.com/google-gemini/gemini-cli/blob/65067659da4db7a7f354379b7aa118b3cf2b749a/packages/cli/src/ui/components/ToolConfirmationQueue.tsx)
    (both Apache-2.0), and how VS Code stacks its notifications,
    [notificationsToasts.ts](https://github.com/microsoft/vscode/blob/1.106.0/src/vs/workbench/browser/parts/notifications/notificationsToasts.ts)
    (MIT). Ideas only; no code was copied.
  - **The same.** Gemini CLI gives one question the room, four lines of it at least, and says how
    many wait ("1 of 3"), so a long one can be read to its end. VS Code shows three notifications at
    most, and lets the first alone take the whole height.
  - **Better here.** Codex and Gemini CLI show one question at a time, Codex the newest of its queue
    first and without a word about the rest. Here jobs ask side by side, and a question waits up to
    30 minutes, so the others can be allowed or denied beside a long one while there is room
    (`one_question_at_a_time_shows_in_pages_and_a_short_one_beside_it_can_be_denied_and_allowed`,
    `a_question_in_pages_leaves_the_next_the_room_to_show_whole`). VS Code takes a notification that
    has no room off the stack, and the ones that stay say nothing of it. Sharing the room evenly
    would be worse than any of these: three questions of 24 lines on a laptop's screen would all be
    cut, and nobody could allow any of them
    (`one_question_shows_whole_before_the_next_takes_more_than_its_start`). Only one is in pages at
    a time, because two would each have half the room and twice the pages.
  - The panel comes before the other questions, because these can take the first one's place once
    that is answered, and because a reply on it can be what the user asked about the question
    (`a_reply_shows_beside_any_question`, `a_question_takes_no_answer_off_the_open_panel`). A short
    question comes before longer pages, because it takes a moment to answer, and then the rest has
    its room.
  - Up to three questions show. Where nobody can allow any of the first three, because of what they
    hide, the first one that can be allowed has the place of the third
    (`one_that_can_be_allowed_has_a_place_before_the_last_that_nobody_can`).
- A panel that can grow while it is open has the room for a page from its first line on: a reply,
  which the brain is still writing, and the list of what the bypass mode let through. So what waits
  beside it changes once, when the panel opens, and then no button moves and no "Allow" goes away as
  more lines come (`a_panel_that_grows_moves_no_button_beside_it`).
  - **Read.** Codex's
    [rendering.rs](https://github.com/openai/codex/blob/7a0bcab5565c6d03567ea54057d93ffe0a8bcf56/codex-rs/tui/src/chatwidget/rendering.rs)
    and
    [renderable.rs](https://github.com/openai/codex/blob/7a0bcab5565c6d03567ea54057d93ffe0a8bcf56/codex-rs/tui/src/render/renderable.rs),
    and Gemini CLI's
    [MainContent.tsx](https://github.com/google-gemini/gemini-cli/blob/65067659da4db7a7f354379b7aa118b3cf2b749a/packages/cli/src/ui/components/MainContent.tsx)
    (both Apache-2.0). Ideas only; no code was copied.
  - **The same.** What a question gets does not depend on how long the reply beside it is. Codex
    gives the question all the lines it wants and the reply what is left. Gemini CLI keeps 40
    percent of the height for what is still being written as soon as there is any of it, so the
    question changes once.
  - **Better here.** Beside a long question Codex can have no line left for the reply, and Gemini
    CLI takes the 40 percent even for a reply of one word and lets the user agree to a question
    whose other lines it hides. Here the panel keeps its title, Close and a page, which is less than
    that on common laptops, and a question that this cuts can still be read to its end before it can
    be allowed.
- The first run's row stands right after the mic, but takes only the room that all else that waits
  leaves, and where that is too little the line names it ("No room for the intro"). A question
  declines itself when its time is up and the first run waits for as long as it takes, so the row
  loses nothing, and it is back once the question is answered or the panel closed
  (`the_first_run_takes_only_what_the_rest_leaves_and_is_named_where_that_is_too_little`). It keeps
  its height when the box is ticked or emptied: in the bottom corners a row that shrank with the
  tick would move "Show me something cool" down to where the box was, and a second click on the box
  would start the recording (`ticking_or_emptying_the_box_moves_nothing`).
- The first run's consent box: the core holds the one tick, and a click on the box is an input of
  its own, `HudInput::ConsentOwnVoice`.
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

- The layout asks the engine that draws the text how many lines each text that may wrap takes, at
  the width, size and weight it is then drawn with (`eileen_hud::text::TextMeasure`), and gives it
  that many, up to a limit of its own. The snapshots match on every OS because the tests ask a
  stand-in.
  - **Read.** gpui's
    [platform.rs](https://github.com/zed-industries/gpui/blob/cdd4e3f8a47e338e8a0f0142f8072668e9612cc6/crates/gpui/src/platform.rs)
    (`PlatformTextSystem` and `NoopTextSystem`) and
    [elements/text.rs](https://github.com/zed-industries/gpui/blob/cdd4e3f8a47e338e8a0f0142f8072668e9612cc6/crates/gpui/src/elements/text.rs)
    (Apache-2.0), iced's
    [paragraph.rs](https://github.com/iced-rs/iced/blob/1778a675d3183f40c2e7cc2ab3234fe03cdba734/core/src/text/paragraph.rs)
    (MIT) and Slint's
    [renderer.rs](https://github.com/slint-ui/slint/blob/8c40384bcc9f3cec75527040cb06e3df2b9c6503/internal/core/renderer.rs)
    (GPL-3.0 or Slint's own licences); for words that stream in, Chromium's
    [caption_bubble.cc](https://github.com/chromium/chromium/blob/ae4226d0da90d148cc5798dd41bcd6da7b2cb2fb/components/live_caption/views/caption_bubble.cc)
    (BSD-3-Clause) and LiveCaptions'
    [line-gen.c](https://github.com/abb128/LiveCaptions/blob/93734270e69a9d5d8a349075604477681c308dfa/src/line-gen.c)
    (GPL-3.0). Ideas only; no code was copied.
  - **The same.** In all three toolkits a layout without fonts asks whatever draws the text, and
    gpui's tests ask an engine whose characters are 0.6 em wide, as here. Live words show their
    last two lines, as both caption windows do, so a new word joins the last line and the ones
    before it hold still; words that are final show their first, which is what a click would run.
  - **Better here.** gpui measures a text it cannot lay out as empty, and nothing says so. Here no
    answer is an answer: the text gets the most room it may have and does not count as shown
    whole, which "Approve the draft" waits for
    (`a_text_that_cannot_be_laid_out_does_not_fit_its_room`). A text keeps the width, size and
    weight it was measured with until it is drawn, so no box can be counted for one text and
    drawn for another (`a_text_is_drawn_with_the_width_size_and_weight_it_was_measured_with`), and
    no answer can push anything out of its place
    (`whatever_the_engine_answers_everything_stays_in_place`).
  - **Since.** The engine that answers is the surface that draws, so the question is part of
    `eileen_platform::hud`, where the frame's types and the surface's trait are too.

- A surface shows and waits, and decides nothing. `eileen_platform::hud` holds the frame's types and
  the trait `HudSurface`: how much room a text takes, the monitor, the user's double-click time,
  draw, hide, one wait for the next event, and a waker for other threads. A click is a place, with
  whether it passed the system's check and how long ago the button went down. What it means, and
  whether it counts, is `eileen_hud::session`'s. WP0's trait handed out a `HudInput`, so each
  system's crate would have had to find what was under the pointer and judge whether it had shown
  for long enough.
  - **Read.** GLFW's
    [cocoa_window.m](https://github.com/glfw/glfw/blob/3.4/src/cocoa_window.m) and SDL's
    [SDL_cocoaevents.m](https://github.com/libsdl-org/SDL/blob/release-3.2.0/src/video/cocoa/SDL_cocoaevents.m)
    (both zlib), winit's
    [pump_events.rs](https://github.com/rust-windowing/winit/blob/v0.30.12/src/platform/pump_events.rs)
    (Apache-2.0) and gpui's `PlatformWindow` in
    [platform.rs](https://github.com/zed-industries/gpui/blob/cdd4e3f8a47e338e8a0f0142f8072668e9612cc6/crates/gpui/src/platform.rs)
    (Apache-2.0). Ideas only; no code was copied.
  - **The same.** From GLFW and SDL, the program asks the window library to wait, with a time after
    which it stops, and an empty event that any thread may post ends the wait. From gpui, the
    layout's output is a plain list, a platform's window only draws it, and a stand-in window takes
    its place in tests.
  - **Better here.** gpui and winit call the program back, a callback for each kind of event, so
    what happens in which order is the system's to say and a test has to play the system. Here there
    is one wait and one answer, and the loop that uses it is ordinary code. winit warns that a
    program which waits so must still draw when macOS asks it to: these windows show a finished
    picture and never draw on demand. A frame with something in it that the surface cannot draw is
    refused whole, because a click here may only agree to what shows; gpui's answer tells only
    whether the scene was presented. The event's own time comes with a click, so a HUD that was busy
    judges it by what showed when it was made.

- The HUD's process is one loop over that wait, and each of its two pipes has a thread of its own
  with a short queue (`eileen_hud::process`).
  - **Read.** Two bars that a program feeds with JSON on one pipe and that send each click back on
    another: i3bar's [child.c](https://github.com/i3/i3/blob/4.24/i3bar/src/child.c) (BSD-3-Clause)
    and swaybar's
    [status_line.c](https://github.com/swaywm/sway/blob/1.11/swaybar/status_line.c) and
    [i3bar.c](https://github.com/swaywm/sway/blob/1.11/swaybar/i3bar.c) (MIT). Ideas only; no code
    was copied.
  - **The same.** All that waits on the pipe is read before anything is drawn, and only the last
    state is.
  - **Better here.** Both bars hold a line of any length in memory; here what is over the protocol's
    limit is skipped as it comes. When a program stops reading and its pipe is full, a click makes
    i3bar wait for it and makes swaybar close both pipes. Here a click waits in a queue of 16, and
    one that finds it full is lost and logged, while the HUD goes on
    (`a_click_the_core_does_not_read_is_lost_and_the_hud_goes_on`). Which ways the pages turn is not
    lost, because the core keeps the words that turn them for the HUD, and would go on doing so: it
    hears the last of it once there is room
    (`a_core_that_was_busy_hears_the_last_of_which_ways_the_pages_turn`). swaybar also gives its
    program up at the first line that it cannot parse; here the HUD says that what it shows may be
    old, and the next state puts it right
    (`a_line_the_hud_cannot_read_shows_that_it_is_out_of_date`). A click is judged after every line
    that came before it (`a_click_knows_what_the_core_said_before_it`), and one made while more
    lines wait than the HUD reads at once counts only if it works at once
    (`a_hud_that_is_behind_takes_only_the_clicks_that_work_at_once`). Something else can move a
    window of the HUD's, and nothing that shows has settled then, as after Chromium moved a prompt
    (`a_window_that_something_else_moved_is_drawn_again_and_all_on_it_is_new`). A HUD that starts,
    as the core starts it again after a fault, asks first whether an app has the screen, so nothing
    but the bypass mode's bar ever shows up on somebody's slides
    (`a_hud_that_starts_while_an_app_has_the_screen_shows_once_it_has_gone`). The events of a window
    come in a row, so a click on the mic can wait behind the start of the slides that take the mic
    away. It mutes all the same (`a_click_on_the_mic_mutes_though_the_mic_has_gone_since`). One test
    plays random histories of what the core, the user and the windows do, and checks after each step
    that the HUD shows what the core said last, or the bypass mode's bar while the rest hides or
    cannot be drawn, that no click on the mic or the bar is lost, and that no other counts too soon
    (`process::tests::walk`).
- The HUD answers a state that has a number with `took` and that number, once it shows the state. So
  whoever started it can tell that it hangs, and when it has room for the next state.
  - **Read.** Receipts in the
    [STOMP 1.2](https://github.com/stomp/stomp-spec/blob/master/src/stomp-specification-1.2.md)
    protocol, the two bars above, the watch over the thread of Chromium's GPU process,
    [gpu_watchdog_thread.cc](https://github.com/chromium/chromium/blob/140.0.7339.80/gpu/ipc/service/gpu_watchdog_thread.cc)
    (BSD-3-Clause), and the pings to Zed's server on another computer,
    [remote_client.rs](https://github.com/zed-industries/zed/blob/v0.200.4/crates/remote/src/remote_client.rs)
    (read for its limits only, since it is GPL). No code was copied.
  - **The same.** As in STOMP, a line that asks with a number gets one answer with that number, a
    line without one gets none, and the answer stands for all that came before it. As in Chromium,
    the thread that does the work shows that it goes on, not one beside it.
  - **Better here.** Neither bar can tell that its program hangs, and both would show its last words
    for ever. The HUD's last words can be "Muted" while Eileen listens. A ping of its own, as Zed's,
    would be answered by the thread that reads the pipe while the windows hang. Here the answer
    comes once the state is on the screen and after everything else that the HUD has to say about it
    (`a_state_is_answered_once_it_shows_and_as_often_as_it_comes`), so one line is both the sign of
    life and the brake on a core that is faster than the screen
    (`of_the_states_that_came_at_once_only_the_last_is_answered`). A HUD that hides or cannot draw a
    state answers it too, because another process could show no more
    (`a_hud_that_hides_or_cannot_draw_a_state_answers_it`), and an answer that finds the pipe full
    is sent later and not lost (`a_core_that_was_busy_gets_the_last_answer_later`).
- A HUD whose windows hang ends itself three seconds after the core has closed its pipe. The core
  ends such a process while it is there. When it crashes nobody else does, and its last picture
  would stay on the screen until the user looks for the process.
  - **Read.** How the processes of Chromium end when the browser is gone,
    [child_thread_impl.cc](https://github.com/chromium/chromium/blob/140.0.7339.80/content/child/child_thread_impl.cc)
    (BSD-3-Clause). No code was copied.
  - **The same.** The thread that reads the pipe ends the process, because the one that hangs would
    not hear of it. Chromium's comment also says why the browser cannot be the one: it may be what
    failed.
  - **Better here.** Chromium ends at once, whatever its process does. Here the windows can go in
    good order, and only those that hang are aborted, so that macOS writes a report that says where
    (`a_hud_whose_windows_hang_ends_once_the_core_is_gone`). The thread that has to see the pipe's
    end is there before the windows, which can hang as they are made
    (`a_hud_that_hangs_as_it_makes_its_windows_ends_once_the_core_is_gone`), and always comes to
    that end: what a core says to windows that hang finds room until it would have ended the
    process.
- Eileen's short notes have a field of their own (`HudState::hint`) and a box of their own, near the
  strip, after who holds the mouse and keyboard. The core had put what came of a lookup that nobody
  asked for among the suggestions, so the HUD offered it as something to say: "Try saying 'Also
  looked up lunch prices.'" And a click on "Muted", or on words that were not for Eileen, did
  nothing at all when nothing told that it was the user's own, as on Linux and so far on a Mac. The
  buttons seemed broken.
  - **Read.** The script mode of rofi,
    [rofi-script.5.markdown](https://github.com/davatorium/rofi/blob/1.7.5/doc/rofi-script.5.markdown)
    (MIT), and what Android 6 did with a press on a permission's switch while another app's window
    covered it,
    [OverlayTouchActivity.java](https://github.com/LineageOS/android_packages_apps_PackageInstaller/blob/cm-13.0/src/com/android/packageinstaller/permission/ui/OverlayTouchActivity.java)
    and the dialog that it opened,
    [OverlayWarningDialog.java](https://github.com/LineageOS/android_packages_apps_PackageInstaller/blob/cm-13.0/src/com/android/packageinstaller/permission/ui/OverlayWarningDialog.java)
    (Apache-2.0). No code was copied.
  - **The same.** A rofi script sends its message apart from the rows to choose from, so nothing has
    to guess which of the two a line is. Android's dialog says why the press did not count and what
    to do about it.
  - **Better here.** The dialog takes the screen until somebody closes it. The note stands beside
    all else, for as long as the HUD shows what the click was on: until that mute ends
    (`a_click_on_muted_that_may_be_a_programs_says_why_nothing_happens`), the words go
    (`greyed_words_leave_after_thirty_seconds_and_the_users_click_runs_them`) or the question is
    over (`a_click_that_may_be_a_programs_says_what_answers_for_as_long_as_she_asks`). It goes
    before what a lookup found, which is there again after it
    (`why_a_click_did_nothing_goes_before_what_a_lookup_found`). The console prints it too, so a run
    in a terminal says it in both places.
  - **What to do instead** is the next step that works in that very run and at that moment. For a
    mute that is the hotkey where the system's shell has one, `m` in a terminal that `--console` can
    read, or else a new start (`CoreConfig::mute_key`,
    `a_refused_click_sends_the_user_to_the_key_that_this_run_has`). For her question about paid
    credits it is yes or no while she listens for that, and once she no longer does, what has her
    ask again (`what_a_refused_click_has_the_user_say_is_the_answer_that_they_clicked`). "Go on"
    would do for that at any time, but while she listens it is a yes to paying, and the click may
    have been a no. So the note has them say yes or no with her name, and "go on" only for a job's
    own question, where a yes would go to the brain
    (`a_refused_click_on_a_jobs_question_has_the_user_get_it_asked_again`). Whoever is muted reads
    first what turns the microphone on. In a call, or while other audio plays, the note says that
    no spoken answer counts (`a_refused_click_says_so_when_no_voice_counts_either`). Without a
    speaker no pause has her ask, and "go on" brings her question, where it brought the answer
    that nobody heard, each time again
    (`without_a_speaker_go_on_brings_the_question_and_not_the_unheard_answer`). In random
    histories, whoever does what the note says gives the answer that they clicked, also when it
    has changed since they read it
    (`whoever_does_what_the_note_says_gives_the_answer_that_they_clicked`).
  - **Its room.** Nothing else tells of the note, or of a job that uses the mouse and keyboard, and
    the strip can be full just then: whoever has a long answer open clicks on "Muted" in vain. So
    the strip leaves these two their room while they show, and a panel goes into pages that much
    earlier, at the page with the words that the user was reading
    (`a_long_panel_leaves_the_notices_room_and_shows_what_the_user_was_reading`). Only what the user
    can answer goes before them: the first question
    (`the_question_to_answer_first_goes_before_the_notices`), and beside it the row about a job, a
    page of an open panel with its answers, the other questions that are short, and the first run's
    row (`what_can_be_answered_beside_that_question_goes_before_the_notices`).
- The core decides when the HUD's process starts, ends and starts again, by the rules that it has
  for the speech process and with limits of its own: 30 s until its first answer, and 10 s from one
  answer to the next (`eileen_core`'s `life`, BUILD.md section 6.4).
  - **Read.** Chromium's
    [gpu_process_host.cc](https://github.com/chromium/chromium/blob/140.0.7339.80/content/browser/gpu/gpu_process_host.cc)
    and
    [gpu_watchdog_thread.h](https://github.com/chromium/chromium/blob/140.0.7339.80/gpu/ipc/service/gpu_watchdog_thread.h)
    (BSD-3-Clause), Firefox's
    [GPUProcessManager.cpp](https://github.com/mozilla-firefox/firefox/blob/FIREFOX_142_0_RELEASE/gfx/ipc/GPUProcessManager.cpp)
    (MPL-2.0), the client that VS Code has for language servers,
    [client.ts](https://github.com/microsoft/vscode-languageserver-node/blob/release/client/9.0.1/client/src/common/client.ts)
    (MIT), i3bar's [child.c](https://github.com/i3/i3/blob/4.24/i3bar/src/child.c)
    (BSD-3-Clause), and how Erlang's nodes find that another one is gone,
    [dist_util.erl](https://github.com/erlang/otp/blob/OTP-28.0/lib/kernel/src/dist_util.erl)
    (Apache-2.0). Ideas only; no code was copied.
  - **The same.** A process that has stayed up for a while is forgiven its earlier ends, as in both
    browsers. A time in which the core did not run itself, because the computer slept or something
    held it up, is not held against a process. Chromium's watch passes over a look that comes more
    than five seconds late, and an Erlang node counts its own ticks in place of the time. The core
    looks twice, which is the second way: what counts as late is a guess, and a healthy process whose
    look is a little less late is killed all the same
    (`a_core_that_did_not_run_ends_no_process_for_that`). That now holds for the speech process too,
    which had been killed after each sleep on a clock that goes on meanwhile.
  - **Better here.** Each of the first four gives up: i3bar when its program ends once, VS Code's
    client at the fifth end within three minutes, and the browsers go on without that process.
    Nothing can stand in for the HUD, and without it nobody sees a question. So the core tries again
    for as long as Eileen runs, after 1 s at first and never more than 60 s apart
    (`each_process_has_its_own_steps_between_restarts`). i3bar and VS Code's client see only a
    program that has ended. One that hangs goes on showing what it last said, so here it is ended as
    well (`a_hud_that_hangs_is_killed_10_s_after_its_last_heartbeat`).
  - Nothing waits for the HUD. While it is gone Eileen listens, speaks and works, and the end of its
    process touches neither what she hears nor what she says
    (`a_hud_that_ends_takes_nothing_else_with_it`).
  - **In the simulator.** The profile `flaky-hud` has a HUD whose process crashes, hangs and loads
    slowly at random, while the user and a program click on what it shows, now and then on the
    picture before. Its seeds run with every pull request, and a test sees to it that they reach
    each of these faults and each click that the core acts on
    (`the_seeds_reach_every_fault_of_the_hud_and_every_click_on_it`). The other profiles stay
    without a HUD, so that the failures stored for them replay as they were found.

- On the strip, the rows that change most often come last: controls first (the mic, approvals,
  the lease, queued jobs, the open panel, Back and "Save a test"), then the heard words, which
  change as they stream, then the thumbnail. Streaming words therefore never move a button under
  the pointer, and controls keep the room when it is short. "Save a test" can come and go with
  every request, so its row is the last of the controls but for the greyed line that a click runs.
- The bypass mode's bar is the last thing to leave the screen: it comes right after the mic, no
  other row takes its room, and it stays by itself while the rest of the HUD hides.
  - **Read.** Chromium's bar while a tab or the screen is shared,
    [screen_capture_notification_ui_views.cc](https://github.com/chromium/chromium/blob/140.0.7339.80/chrome/browser/ui/views/screen_capture_notification_ui_views.cc)
    (BSD-3-Clause), Android's chip while the screen is recorded,
    [ScreenRecordChipViewModel.kt](https://github.com/aosp-mirror/platform_frameworks_base/blob/android-16.0.0_r2/packages/SystemUI/src/com/android/systemui/statusbar/chips/screenrecord/ui/viewmodel/ScreenRecordChipViewModel.kt)
    (Apache-2.0), and how three coding agents show that they no longer ask: Gemini CLI's
    [ApprovalModeIndicator.tsx](https://github.com/google-gemini/gemini-cli/blob/65067659da4db7a7f354379b7aa118b3cf2b749a/packages/cli/src/ui/components/ApprovalModeIndicator.tsx),
    Cline's
    [AutoApproveBar.tsx](https://github.com/cline/cline/blob/v3.45.0/webview-ui/src/components/chat/auto-approve-menu/AutoApproveBar.tsx)
    and Roo Code's
    [AutoApproveDropdown.tsx](https://github.com/RooCodeInc/Roo-Code/blob/v3.40.0/webview-ui/src/components/chat/AutoApproveDropdown.tsx)
    (all Apache-2.0). Ideas only; no code was copied.
  - **The same.** From Chromium, a bar of its own for as long as it lasts, with the button that ends
    it. From Android, the time on it, in a colour of its own.
  - **Better here.** Chromium's bar has a "Hide" link, and the sharing goes on without it. Here only
    the end of the mode takes the bar away: it keeps its room on a screen with no room for anything
    else, and it is never fainter than 85 percent. Ending Android's recording takes two taps, one on
    the chip and one in a dialog. Here one click is enough, whoever makes it, and it works at once,
    also while the display is out of date or a drawing failed, because all it can do is make Eileen
    ask again (`a_click_ends_the_mode_at_once_whoever_made_it`). The three agents say in their own
    window that they do not ask ("YOLO" in Gemini CLI and Cline, which sends the user to its settings
    to turn it off), without an end in time or a word on what went through. Here the bar says until
    when, and how many calls the mode let through.
  - The time is rounded up, and it is that of whatever lasts longest, which is also named first, so
    nobody takes the mode for over while something is still allowed. Several names start with their
    number ("For 3: "), because a line that is cut would not say how many are missing. While the
    display is out of date the bar stays and says "Everything may be allowed".
  - While the HUD hides, the bar leaves out what the mode is on for. It hides for an audience, among
    others, and the name of a task is not for them.
- The list of what the bypass mode let through says for each call what Eileen would have done
  without the mode: ask, or refuse.
  - **Read.** Santa's monitor mode, in its
    [README.md](https://github.com/northpolesec/santa/blob/2026.8/README.md) and
    [SNTCommonEnums.h](https://github.com/northpolesec/santa/blob/2026.8/Source/common/SNTCommonEnums.h),
    which lets a Mac run programs that its lockdown mode would stop and keeps a record of them, and
    Codex's list of what its reviewer denied,
    [auto_review_denials.rs](https://github.com/openai/codex/blob/7a0bcab5565c6d03567ea54057d93ffe0a8bcf56/codex-rs/tui/src/auto_review_denials.rs)
    (both Apache-2.0). Ideas only; no code was copied.
  - **The same.** From Santa, a mode that lets everything through still notes what the strict one
    would have stopped, and marks it as that. From Codex, the newest call first, each as the one
    sentence that the question would have had.
  - **Better here.** Santa's record is a database for whoever looks after the computer's rules. Here
    the bar counts the calls while the mode is on, and a click on the count shows them to the user
    who turned it on. Codex keeps the last ten and drops the others without a word, and here the
    list says how many older ones are missing. Each call has its age and its owner, because the user
    comes back to it later, with several tasks behind them.
  - Eileen's own words come before the name of whoever made the call ("I would have refused. 2 min
    ago, by fix the build"). The name is someone else's, so a long one or one that reads like a
    sentence could otherwise hide or answer what she says
    (`no_name_keeps_the_user_from_reading_what_would_have_become_of_a_call`).
  - The bar's count is a button only while the display is up to date and the rest of the HUD shows:
    out of date there is no count to click on, and an audience is not to see the list.
- An open panel takes the room it needs on the strip before the row of Back and "Save a test", the
  heard words and the thumbnail, which show only in what it leaves: the panel is what the user
  asked to see, or a question to answer, and placing it after them would let them move its
  buttons.
- A panel with no room for all of its blocks shows them in pages, and so does an approval with no
  room for all of its summary. What a click on a later page agrees to has been on the screen,
  because the user got there only through every page before it.
  - **Read.** Two devices whose small screen is the last check before a payment, Trezor's
    [paragraphs.rs](https://github.com/trezor/trezor-firmware/blob/core/v2.9.3/core/embed/rust/src/ui/component/text/paragraphs.rs)
    (GPL-3.0) and Ledger's
    [nbgl_use_case.c](https://github.com/LedgerHQ/ledger-secure-sdk/blob/v24.0.0/lib_nbgl/src/nbgl_use_case.c)
    (Apache-2.0), KOReader's
    [readerrolling.lua](https://github.com/koreader/koreader/blob/v2025.04/frontend/apps/reader/modules/readerrolling.lua)
    (AGPL-3.0), and Codex's
    [approval_overlay.rs](https://github.com/openai/codex/blob/7a0bcab5565c6d03567ea54057d93ffe0a8bcf56/codex-rs/tui/src/bottom_pane/approval_overlay.rs)
    and
    [pager_overlay.rs](https://github.com/openai/codex/blob/7a0bcab5565c6d03567ea54057d93ffe0a8bcf56/codex-rs/tui/src/pager_overlay.rs)
    (Apache-2.0). Ideas only; no code was copied.
  - **The same.** From Trezor, the pages are cut from the top of the text, one after another, and
    the place is a paragraph and a spot in it, not the number of a page. From KOReader, only turning
    a page changes that place: when the room changes, the page is the one that has it. From Ledger,
    what the user agrees with comes after the last page.
  - **Better here.** A value too long for Ledger's page shows its start and a "More" button that
    nobody has to press, and Codex opens the whole of a long command at a key, but takes the yes
    without it. Here there is no way to the button but through the pages. "Next" waits until its
    page has shown for half a second, or the double-click time when that is longer, and where a
    click can agree to what the pages say, only one that a device made turns to the next. A test
    plays every order of four turns, clicks on "Approve the draft", changes of the room and the
    size, and another question that comes or goes, each drawn, not drawn yet or failed to draw, and
    finds none where a draft is approved before each of its lines was on the screen for that long
    (`every_order_of_turns_and_changes_approves_a_draft_only_once_all_of_it_was_there_to_read`). A
    second one finds the same of an approval
    (`every_order_of_turns_and_changes_allows_a_question_only_once_all_of_it_was_there_to_read`).
  - The pages of an approval are of up to 24 lines each, with Deny on every one and Allow on the
    last (`the_pages_of_a_question_say_all_of_it_once_and_in_order_and_the_last_one_allows_it`). Its
    place is kept by its id: it stays while another question comes first, and starts over when the
    question asks anything else or was closed
    (`a_question_keeps_its_page_while_another_comes_first_and_starts_over_when_it_is_asked_again`).
  - What belongs together is on one page: a heading and what it is about, a list's row, a question
    and its answers. Only what no page has room for is cut: a row goes on on the next under its head
    again, with its button at its end, and a question has its answers after its last line
    (`what_belongs_together_is_on_one_page`). A question's picture is made lower first, down to 96
    pixels, so most questions need no pages.
  - Every page is as high as the tallest, so "Back", "Next", Deny and Close stay where they are
    (`nothing_moves_when_a_page_turns`, `nothing_moves_when_the_page_of_a_question_turns`), and the
    place of "Next" on the last page stays empty, so no double click lands on another button. A
    reply that streams in changes only the page that was the last
    (`a_reply_that_streams_in_changes_only_its_last_page`).
  - Which page shows is the HUD's own, and turning one sends nothing: only the engine that draws the
    text knows where a line ends. The pages start over when another panel opens, another scenario's
    preview included, and for an approval or a panel that a click can agree to also when it says
    anything else, or when any of its lines ends elsewhere than when it was read: at another size,
    in another font, or once the engine can lay out a text that it could not lay out for a moment.
    For that, each layout adds up all that the engine was asked and answered about the text, and a
    place counts only where the sum is the same
    (`a_panel_that_asks_starts_over_when_the_engine_breaks_its_lines_elsewhere`,
    `a_question_starts_over_at_another_size_and_when_the_engine_breaks_its_lines_elsewhere`). "Back"
    works at once, whoever clicks it.
  - The list of what the bypass mode let through gets its new calls at its top. So the place in it
    is counted from its end, and a page stays at the calls that the user reads, while the first page
    always has the newest ones
    (`a_page_of_a_list_stays_at_its_rows_when_others_come_and_go_at_its_top`). The machine panel,
    where what is paused comes and goes at the top, counts the same way. Browsers do as much for a
    text that grows above what the reader sees
    ([scroll anchoring](https://www.w3.org/TR/css-scroll-anchoring-1/)).
- "Next page" and "previous page" turn a page as the user's own click does, so nobody needs a mouse
  to read a text to its end (acceptance 9).
  - **Read.** The page commands of Talon's community, for people who work hands-free
    ([pages.talon](https://github.com/talonhub/community/blob/9ee6baaa4c9f7ecb5d2764be08e3d0177de159cd/tags/pages/pages.talon),
    MIT), and the pager of the displays that Alexa has
    ([pagercomponent.cpp](https://github.com/alexa/apl-core-library/blob/v2024.3.0/aplcore/src/component/pagercomponent.cpp),
    Apache-2.0).
  - **The same.** Talon has the commands only in an app that says that it has pages. A display tells
    Alexa which page of how many shows and which ways it turns, and again when that changes. Here
    the HUD tells the core which ways its pages turn (`HudInput::Pages`), so "next page" is for the
    app in front only while none turns, and on the last page Eileen can say that it is the last
    instead of turning a page in the app.
  - **Better here.** Both turn a page whenever they are asked. Here the words keep to the rules of a
    click: "next page" leaves a page only after it has shown for half a second, and nothing turns
    once what was on the screen says something else
    (`words_turn_only_a_page_that_is_still_on_the_screen`). It takes a second or so until words are
    understood. In that time another question can come, or the one that they are for can go or show
    its last page at a click, and then another text is the first that turns. So the words turn only
    the text that was the first when the user began to say them
    (`words_for_one_text_never_turn_another_that_came_since`,
    `words_for_a_question_never_turn_the_panel_when_the_question_no_longer_turns`), wherever it has
    moved since (`words_count_though_the_page_that_they_turn_has_moved_since`). The core sends whole
    states, again and again, so the words come with the id of their turn: they turn one page,
    however many states have them, and none when the HUD has just started
    (`words_turn_a_page_once_and_by_the_rules_of_the_user_s_own_click`).
  - The words also turn the pages of a text that a click can agree to, which a program's click does
    not. Without that, someone who answers with the approve hotkey could not read past the first
    page. The words agree to nothing by themselves. Whether they are the user's is for the core to
    say, as with every command.
  - A question's page turns before the open panel's, because a question waits for an answer
    (`words_turn_the_question_before_the_panel`).
- The machine chip gets its own overlay row rather than a place in the indicators row: its
  words ("spare paused: Resolve, 6 GB") need most of the column's width.
- With `hud.show_transcript` off the heard line is not drawn at all, greyed lines included;
  "that was for you" still runs a greyed line by voice.
- The live thumbnail sits in the strip, where BUILD.md puts the DWM thumbnail, at the strip's
  far end so a new thumbnail never moves the controls.
- `hud.scale` is held to 75 to 300 percent and `hud.opacity` to 20 to 100 percent in the
  layout, whatever value arrives, so a typed setting can neither hide the HUD nor push it off the
  screen. The smallest text is then 9 pixels high on a monitor at 100 percent, where half size would
  make it 6. On a work area too small for the column the scale drops further until it fits. High
  contrast draws at full opacity.
- While the strip asks something, names what waits, has a panel open or shows the bypass mode's bar,
  it is drawn at no less than 85 percent, so a faint `hud.opacity` cannot hide what a click agrees
  to, that something waits (`the_line_that_names_the_rest_can_be_read_however_faint_the_hud_is`), or
  that everything is allowed. With none of these it is as faint as the user set it.
  - **Read.** Chromium's Live Caption,
    [caption_bubble.cc](https://github.com/chromium/chromium/blob/ae4226d0da90d148cc5798dd41bcd6da7b2cb2fb/components/live_caption/views/caption_bubble.cc)
    (BSD-3-Clause), and WCAG 2.2 on the
    [contrast of text](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html). Ideas
    only; no code was copied.
  - **The same.** The user's opacity counts, but not where it would hide the words: in place of a
    colour that is fully transparent Chromium draws its own.
  - **Better here.** In Chromium one percent of opacity passes, except on macOS, where a fault in
    drawing holds it higher. Here the least follows from what can be read: at 85 percent every text
    on the strip has a contrast of at least 4.5:1 with its background, whatever is behind the HUD
    and in both themes (`every_text_on_a_strip_that_asks_stands_out_on_any_background`). Secondary
    text had 3.8:1 there and the hint under a greyed line 3.6:1, so both are lighter now.
- `hud.opacity` alone says how much shows through the HUD: its boxes are opaque. They let a tenth
  through themselves at first, and the window's opacity came on top. So the HUD was translucent at
  100 percent too, and at the default of 90 percent the line of a failed job had a contrast of 3.5:1
  over a white page. Now every text of both windows has at least 4.5:1 at the default, whatever is
  behind the HUD (`every_text_stands_out_on_any_background_at_the_default_opacity`).

## Outcome

Open.
