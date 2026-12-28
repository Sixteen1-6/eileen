# wp10/desktop-focus

## Progress

- `wp10/desktop-focus`, on #94's branch (feature): `LinuxDesktop` in `eileen-desktop-linux` serves
  `Grounding::focused_element` and `Grounding::selection` from the accessibility bus (AT-SPI2), on
  which `desktop_selection` and more of `desktop_state` rest. It is the third of the pull requests
  that Linux window reading and control comes in, after the window list (#94) and the server's wiring
  (`wp10/amend-desktop-server-linux`), and before the tree and the presses. The code for both that was
  cut from #94 (8043100db) was gone through again; what changed is under Surprises. Tests:
  `eileen-desktop-linux::it::grounding::focus` and `::marked`, on two private buses with fake apps,
  and the unit tests of `controls` and `handle`. The caret's place, the tree and presses still refuse.
  It advances BUILD.md 6.12 acceptance 3 by a piece of phase L2, and the item stays open.

What the two calls say:

- **What has the focus.** AT-SPI2 has no call for it, so the window in front is searched breadth
  first for an object that is `FOCUSED`, and then all that is in that object, until nothing in the
  last one found says it too. A list and its row both say it, and Qt Quick says it of every focus
  scope around the item that has it (`qaccessiblequickitem.cpp` takes it from `hasActiveFocus()`),
  with plain items between that do not. No window in front, so also while GNOME Shell has the
  keyboard, is `None`. Where nobody knows, it is an error: `DeadlineExceeded` when an app or an object
  did not answer, `Unavailable` when a part of the window is another connection's or past the limits
  (64 levels, 2,000 objects). An object with the focus is told only when all that is in it was read
  too, since it may hold the password field that has it.
- **Long lists.** An object that has more children than there is room for, that manages its
  descendants, or whose app has no `GetChildren` waits until the rest of the window was read. Its
  children are then read by index, eight at a time with all that is in them, each such list in turn.
  So a folder or a log of thousands of rows costs nothing where the focus is beside it, and no more
  than the rows up to the focus where it is in it.
- **Names.** `src/controls.rs` turns AT-SPI2's roles and interfaces into UI Automation's control types
  and patterns, for the tree too. Only a text, an entry or a password field that can be changed is an
  `Edit`, only the document roles that an app sets itself are a `Document`, and an unknown role is
  `Custom`. A `document frame` is `Custom` too: in Chromium and WebKit it is what a page's own
  `role="document"` becomes, and the server asks for no approval of a key typed in a `Document`. How
  an element is pressed is not told, since having an `Action` does not say what a press does.
- **Password fields.** By the role `password text`, or, for every element that serves `Text`, by
  displaying a mask, or nothing, for what it holds. One that does not answer that, or whose app cannot
  (Qt before 6.5), counts as one too. It is `Refused` before its marked ranges are asked for, so not
  even their length is known.
- **Marked text.** The element's marked ranges, each on a line of its own, at most 4,000 characters
  after what `sanitize` takes out. It is told only when the same window is in front before and after
  the read and is no private one either time, as far as this crate knows; which other windows are left
  alone is the server's to say. An element without `Text` is `Unavailable`. The clipboard is never
  read, so asking for it too is `Unavailable` where nothing is marked.
- **Time.** All of a call ends within the caller's deadline, 500 ms in a look of the desktop server.
- **Handles.** `handle_of` puts the bus name and the path of an object into an `ElementHandle`, and
  `object_of` takes only what that makes, so the tree and the presses find an element again without a
  table. What that rests on is in `src/handle.rs`. No call here returns one: `ElementInfo` has no
  place for it.

## Findings for other packages

- **A secret at the end of a cut text** (WP5). The contract has the marked text cut at 4,000
  characters by the system's side, so one that lies across the cut reaches the server's redactor as a
  half, which it may not know for a secret. Read in the code, not tried.
- **What "no way to tell" is** (WP5). `Grounding`'s docs name no error for an element that has no
  marked text to give, nor the 4,000 characters, which are in the contract's `Selection`. Linux
  answers `Unavailable`, which `PlatformError` has for that.
- **macOS has no table of names yet** (WP13). `docs/MACOS.md` states the rule of `Edit` and
  `Document`, and `eileen-desktop-mac` has no code for either; `controls.rs` can serve as a pattern.

## Surprises

- The code that was cut from #94 read 4,000 characters and took the invisible ones out afterwards. A
  cut text could then be shorter than 4,000, which the server takes for one that is whole.
- It asked only the text roles whether they hide their text, and by the role alone. A field of any
  other role that displays a mask was read.
- A search that stopped at a web view whose page did not answer named the view, as no password
  field. One that looked only at the direct children of what has the focus named a page for the
  password field two levels down in it. So all that is in an object has to be read before it is told.
- A listing that read a long list whole before it looked at any of it, one index after the other,
  took all of the 500 ms at 3,000 rows, each time anew, though the fourth row had the focus.
- GTK 4.22, Ubuntu 26.04's, gives a field the role `password text` by its input purpose, password or
  PIN, even while it is empty or shows its text (`gtk/a11y/gtkatspiutils.c`). GTK 4.14 gives
  libadwaita's password row the role `text`.
- The role list has 131 entries at at-spi2-core 2.60; `switch` (130) is new.

## Decisions to record

- An app that serves a text and cannot say what it displays has that text refused, marked or not. The
  other way was to go by its role, as `Atspi::text` did until now. The cost is that Qt before 6.5 gives
  no text at all, though its password fields have the role.
- Marked text is told only when the same window is in front before and after, not only the same app: a
  browser's private window is the same app.
- An element's box is left empty and not given relative to its window.
- An empty field without the role `password text` is told as no password field, although nobody can
  know: there is nothing in it whose display would show whether it hides it. If every empty text field
  counted as one, no empty search box, form or new mail could be typed in, since the desktop server's
  rules block all typing into a password field. The cost is under the known limits.

All four are WP10's choices, merged under the owner's word of 2026-12-20 that an amendment may merge
once its checks pass; not an owner decision, and open to the owner's word.

## Measured, and not yet verified

- On a WSL2 machine (Ubuntu 24.04, 12 cores), debug builds, private buses, nine fake apps, nothing
  else running, on 2026-12-28, the object with the focus being the last of its list: finding it among
  200, 1,000 and 1,900 objects takes about 30, 120 and 225 ms, and the marked text 5 ms more. One object
  at a time instead of eight, it was 73 to 90, 350 to 430 and 650 to 810 ms, so the largest would not
  fit into the 500 ms of a look.
- The same for a list that is read by index: 1,000, 1,500 and 1,900 rows take about 170, 250 and 320 ms
  up to the last row, and the fourth row of 1,500 or of 3,000 takes 6 ms. A list of 3,000 whose last
  row has the focus is `Unavailable` after about 340 ms, once 2,000 objects were read.
- With other builds on the machine all of these took two to four times as long, and the longest did not
  end within 500 ms. A real app answers from its main loop and may be slower too.
- The crate's 104 tests take 3.7 s. Those of `grounding` passed 18 times of 18 beside 24
  busy loops.
- Not seen on a GNOME 50 desktop: any of it. So not checked are which object Ubuntu's own apps,
  Firefox and Chrome mark as `FOCUSED`, whether 2,000 objects are enough for a page, and how long
  they take to answer.
- Known limits, read in the toolkits' sources: a WebKitGTK page is on the bus through a connection of
  its own, so what has the focus in it is not found and the call is `Unavailable`. A page's marked text
  that spans several elements is told by the element with the focus as placeholders for its children.
  Qt counts UTF-16 units, so its ranges are off behind an emoji. Firefox's role for a page's
  `role="document"` was not looked up.
- What has the focus in a window of more than 2,000 objects can be `Unavailable`: when it comes after
  them, or when it is itself something that holds so many, such as a long page with nothing in it that
  has the focus.
- An empty field that hides its text and has the role `text`, as libadwaita's password row on Ubuntu
  24.04 (GTK 4.14.5, libadwaita 1.5.0), is told as no password field until something is typed in it.
- A field that shows its text at the user's wish, on GTK 4.14, reads as any other text field, and so
  does one with a mask that GTK would not choose itself.
