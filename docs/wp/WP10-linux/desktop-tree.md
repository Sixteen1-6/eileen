# wp10/desktop-tree

## Progress

- `wp10/desktop-tree`, on `wp10/desktop-focus` (amendment): `LinuxDesktop` in `eileen-desktop-linux`
  serves `Automation::tree`, `refresh` and `states` from the accessibility bus (AT-SPI2), and the
  desktop server on Linux takes its `Automation` from it. So `desktop_tree` and the element conditions
  of `desktop_wait_for` answer there, from `eileen-desktop call` too. It is the fourth of the pull
  requests that Linux window reading and control comes in, after the window list (#94), the server's
  wiring (`wp10/amend-desktop-server-linux`) and the focus (`wp10/desktop-focus`), and before the
  presses (#112). `invoke`, `set_value`, `find` and closing a window still refuse. Tests:
  `eileen-desktop-linux::it::grounding::tree` and `::atspi`, on two private buses with fake apps, the
  unit tests of `controls` and `atspi::element`, `eileen-desktop::tree::tests`, and
  `eileen-desktop-linux::session::linux_session`, where the program itself reads zenity's windows. It
  advances BUILD.md 6.12 acceptance 3 by a piece of phase L2, and the item stays open.

What the three calls say:

- **The tree.** Breadth first, the window first under its listed id, each element after the one it is
  in. It is read only while the window's app lists it, so the shell's stage, the title bars that
  `mutter-x11-frames` draws and a closed window have none. Which windows are private or of an app that
  nobody knows is the server's to say, and it asks before this is called.
- **What it could not see.** `truncated` says that a node, depth or time limit ended the read, that an
  object did not answer, that a part is another connection's (as a WebKitGTK page is), or that a name
  was cut at 1,000 characters. A read ends at four fifths of its time, so that what it found is still
  told. An object of which one part does not answer is left out and not told with that part empty.
- **What is out of sight** is the pattern `ItemContainer`, which the server puts into the words "Rows
  out of sight were not read" with the element's number. Every list, tree and table has it, since GTK 4
  makes elements only for some two hundred rows of a `GtkListView` and no app says which lists do so.
  The window has it when something was passed over for being out of sight: a closed menu, a page
  behind another, or what an app does not show. In a document all is read, scrolled away or not.
- **Presses.** The patterns by which a control is pressed come from the names of its first eight
  actions, asked one by one with `GetName`, against a table of 17 names in `src/controls.rs`, each with
  the toolkits' sources that have it. An action of any other name is told as nothing. A control has one
  only while it is `SHOWING` and `SENSITIVE`, and a text field, a document and a window never do.
- **What a field hides** is in no value and no name, and its length is not either (below).
- **`refresh` and `states`** ask each element anew, eight at a time. `None` is one that its app no longer
  has or shows, `NotFound` a window that is gone, `DeadlineExceeded` an app that left any question
  unanswered. A handle of another app's object is `Invalid`. The handles name a bus and a path, so
  they are the same in each read and each process.
- **No element has a place.** A Wayland desktop tells no program where a window is, and GTK 4 answers
  0,0 for its own. A place within the window would be read as one on the screen.

What names can tell of a hidden text, and the rule for each:

- GTK 4 makes the name of a button, a cell, a row, a label or a plain widget from all that is in it, a
  password field's text included, and as that is, not as the dots (`gtk/gtkatcontext.c`, the same in
  4.14.5 and 4.22.2). In an app that calls itself GTK, or does not say what it is, such an object has no
  name while something in it hides its text or was not read.
- Chromium does the same with the dots, whose number is the length. A row of one mask character is told
  as a single one, in every name.
- What is in a field that hides its text has no name, and neither has an object that hides its text and
  has no text field's role. A field keeps its name, which is its label.

## Findings for other packages

- **What an empty place does in the server** (WP5), checked in each file that reads one:
  - `tree.rs` printed `@0,0 0x0` in a close look. It prints no place now, for any system. A large
    drawing without a name is no line of the outline on Linux, since only its size gives it one.
  - `recheck/label.rs` finds what stands in the middle of a control by its place, so on Linux it finds
    nothing there. What is under a press by name, the control itself, what is in it and the one that
    holds it, does not go by places. The pull request that brings presses (#112) has to say whether
    that is enough: an AT-SPI press reaches the object itself and no point on the screen, but WebKit
    passes it on to what is in the middle.
  - `intent.rs` marks the whole window for an element without a place, and that has none either, so
    there is nothing to mark. `alternatives`, which nothing calls yet, finds none.
- **An element on a GTK 4 page that is no longer shown** (#112). GTK 4 says of every object that it is
  showing, asked by its handle, though the tree leaves the hidden pages of a `GtkStack` out. So `refresh`
  cannot tell, and a press has to make sure in another way, such as a new read of the window.
- **`Automation::find`** is called by nothing, on any system: the server finds elements in the tree.
  Linux refuses it, and it could go from the trait (WP0).

## Surprises

- GTK 4 never says `ENABLED`, only `SENSITIVE` (`collect_states` in `gtk/a11y/gtkatspicontext.c`), so a
  rule that asks for both, as this piece was meant to have, leaves every GTK 4 button without a press.
  GTK 3, Qt, Chromium and Firefox say both or neither, so `SENSITIVE` alone is asked for.
- `GetActions` gives GTK 4's names translated and leaves out the actions that are off, so its places are
  not those of `DoAction`. `GetName` is translated by no toolkit that was read.
- Every cell of a GTK 3 tree has the action `expand or contract`, also one that has nothing in it.
- Chromium and Firefox call a press on something else's behalf `clickAncestor`.
- zenity's whole tree is on the bus under weston without a seat, and without accessibility turned on.

## Decisions to record

- What a control's actions do is told only for names that a toolkit's source shows. The cost is an app
  with names of its own, whose controls are told without a press.
- A text field's `activate`, which is Enter in it, is not told, since the server asks for no yes before
  a press on an `Edit`.
- Every list, tree and table is told as one that can have more rows, also where all are there.
- A name that a password field's text may be in is dropped whole, and not searched for the text: that
  would mean reading it.
- The desktop server's `crates/eileen-desktop/src/backend.rs` takes Linux's `Automation`, and
  `tree.rs` prints no place that nobody knows. Both are WP5's.

All five are WP10's choices, merged under the owner's word of 2026-12-20 that an amendment may merge
once its checks pass; not an owner decision, and open to the owner's word.

## Measured, and not yet verified

- On a WSL2 machine (Ubuntu 24.04, 12 cores), debug builds, private buses, nothing else running, on
  2026-12-28: the tree of a window of 200, 1,000 and 2,000 objects takes 47, 221 and 440 ms from the
  fake app, a quarter of them buttons and a quarter fields with text. Asked one object at a time and
  not eight, it was 156, 770 and 1,550 ms. The server gives a look inside a window 2.5 s and at most
  2,000 objects, and the read ends itself after 2 s.
- The same for zenity 4.0.1 on GTK 4.14.5, whose main loop answers one question after another: about
  20 ms for its 17 objects with an entry, 19 with a password and 20 with a form, and about 120 ms for
  the 124 it makes for a list of 400 rows. That is 1 ms for each object, so 2,000 of them would take
  the 2 s, and a longer window is then told as cut. A call of the program with such a small window
  takes 40 to 60 ms in all.
- zenity ran here from its Ubuntu 24.04 package, unpacked and not installed, under weston's headless
  backend, where the three session tests pass. Text got into the password field through
  `EditableText.SetTextContents`, which any program on the bus can call, since weston has no keyboard
  there. With the rule for hidden text switched off, no name in zenity held the text either: that GTK 4
  puts it into names was read in its source, and seen only with the fake app.
- With 24 busy loops on the machine the 39 tests of the tree and the client passed 3 times of 3. The
  crate's 117 tests take 4 s.
- Not seen on a GNOME 50 desktop: any of it. So not checked are how much of Ubuntu's own apps, of
  Firefox, Chrome and Qt apps comes within the limits and the time, what their controls call their
  actions, and how they mark what is out of sight.
- Known limits, read in the toolkits' sources: an object that a GTK app names after another one which is
  not in it, and which holds a password field, has that field's text in its name. An empty field with
  the role `text`, as GTK 4.14 gives a password entry, is told as no password field until something is
  typed in it. Qt drops the states of what has scrolled away, so it is not told, and the window says
  that something is out of sight.
