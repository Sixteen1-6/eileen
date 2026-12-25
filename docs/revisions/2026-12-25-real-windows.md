# Eileen's own control of real windows, small and ahead of S1

2026-12-25, for WP5 and WP13. The owner said yes to building the program that lets Eileen control
real windows next, and expects harder work on the screen to go to models such as Skydive
([OWNER-DIRECTION.md](../OWNER-DIRECTION.md), 2026-12-25). Decision
[D112](../DECISIONS.md#d112-eileens-own-control-of-the-screen-stays-small-and-harder-work-goes-to-a-model-that-drives-it)
says what that means: ten of the eighteen desktop tools, those that make one direct call.

- Section 0: they come ahead of slice S1, macOS before Windows, and are tried on GitHub's
  computers. What moves the mouse, types or takes a picture still waits.
- Section 2.1 rule 1: how an app that Eileen opens on macOS gets none of her variables.
- Section 2.6: the ten tools, what goes to a screen driver instead, and that the other eight and
  the lease keep their design. Coordinates on macOS are points, and apps go by their bundle
  identifier there. What a launch answers when the app's window cannot be checked.
- Section 3.1: the crate `eileen-desktop-mac`, and the frameworks that it alone may link. Section
  4.1 lists them, and `lint-repo` check 10 allows them there. `eileen-desktop-win`'s row gains the
  supervisor, through which it starts apps.
- Section 3.4: the trait `WindowControl`. Until now nothing said through which trait
  `desktop_window` moves or closes a window. `Automation::states` reads what a field holds, which
  `desktop_tree`'s answer has a place for and no trait gave, and whether a control is greyed out, on
  or open. `Grounding::app_id` names a window's app, by which the target categories go.
- Section 6.7: what of WP5 comes first, with acceptance 14. Section 6.14: the same for WP13.
- [MACOS.md](../MACOS.md): what each of these traits is made of there, how a window of the window
  server is matched to its element, how an app is opened, why closing a window asks first there, and
  why the text of a document is not set.

The tools' contract changes with WP5's pull requests, which own it: `desktop_tree`'s answer gets a
place for greyed out, on and open, `desktop_launch_app`'s for the reason that a window is not known,
and the docs of `Rect` and `Point` the points of macOS.
