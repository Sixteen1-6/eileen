# What the HUD shows and what a click on it says

`claude/project-thread-4aet1j`, 2026-12-25, after WP8's layout and the logic of its clicks (#988 to
#1210) gave the provisional `eileen_contracts::hud` what they needed. Section 3.3.6 now reads as the
module does, and section 2.9 says when a click counts.

- **A click names what the user saw,** because it can cross a newer state on its way to the core.
  `Mute` and `Unmute { epoch }` take the place of `ToggleMute`, so a click made to mute never opens
  the microphone. `Back { show }` and `SaveScenario { turn }` name what the strip offered, which
  `Indicators` holds as `go_back` and `save_test`. An error has the id that `Fix` sends back, and
  the voice picker has one for `Answer`. `ConsentOwnVoice { ticked }` is the first run's box, which
  had no input of its own.
- **A route proposal is accepted by `AcceptRoute`,** not by `Answer`. For a link to an app's
  scripting interface the click is the whole approval (section 2.5), so only a physical one counts.
  The panel says which of the three kinds it is.
- **`CommonSettings`** is the settings panel that section 2.9 asks for; `Settings` is a proposal.
- **Section 2.9** has a paragraph of its own on clicks: how long a control must have shown, which
  clicks work at once, that one which agrees to somebody's words is offered only while the user sees
  all of them, and that it is the core, not the HUD, that refuses a click which is not physical.
- **Section 2.6** says when the HUD offers Back.

The module stays provisional: the windows (`eileen-hud-win`) are not built yet and may still change
it. No decision changes.
