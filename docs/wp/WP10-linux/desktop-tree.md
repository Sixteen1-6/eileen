# wp10/desktop-tree

## Progress

- `wp10/desktop-tree`, on `wp10/desktop-focus` (amendment): `LinuxDesktop` in `eileen-desktop-linux`
  serves `Automation::tree`, `refresh` and `states` from the accessibility bus (AT-SPI2), and the
  desktop server on Linux takes its `Automation` from it. So `desktop_tree` and the element conditions
  of `desktop_wait_for` answer there, from `eileen-desktop call` too. It is the fourth of the pull
  requests that Linux window reading and control comes in, after the window list (#94), the server's
  wiring (`wp10/amend-desktop-server-linux`) and the focus (`wp10/desktop-focus`), and before the
  presses (#112). `invoke`, `set_value`, `find` and closing a window still refuse. Tests:
  `eileen-desktop-linux::it::grounding::tree`, `::grounding::names` and `::atspi`, on two private buses
  with fake apps, the unit tests of `controls` and `atspi::element`, `eileen-desktop::tree::tests`, and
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
- **What a field hides** is in no value and, but for the limits under Measured, in no name, and its
  length in nothing. A text is told only if the field displays it once it is read, and a row of masks
  never. A name that a toolkit can make of a field's text is told only where something proves what it
  is, as the next part says: every name of a GTK 4 app, a window's title too, in the window list of
  `wp10/desktop-grounding` as well, and elsewhere those of combo boxes and text fields. Where nothing
  proves it, what is told in its place comes from somewhere else, or it is empty.
- **`refresh` and `states`** ask each element anew, eight at a time. `None` is one that its app no longer
  has or shows, `NotFound` a window that is gone, `DeadlineExceeded` an app that left any question
  unanswered. A handle of another app's object is `Invalid`. The handles name a bus and a path, so
  they are the same in each read and each process.
- **No element has a place.** A Wayland desktop tells no program where a window is, and GTK 4 answers
  0,0 for its own. A place within the window would be read as one on the screen.

### What proves a name

GTK 4 makes names of what an object holds or is named after, a password field's text included, and as
that is, not as the dots (`gtk_at_context_get_text_accumulate` in `gtk/gtkatcontext.c`, the same in
4.14.5, 4.16.12, 4.18.6, 4.20.3 and 4.22.2). It says neither what a name is made of nor of all that is
in an object: what is in a widget of the role `presentation`, or in a label's popover, is in no list.
And a field can be emptied, hidden or gone by the time it is looked for. So a rule that looks for a
field and tells the name when it finds none is wrong however many places it looks in. Of an app of
GTK 4, or one that does not say what it is of, a name is told only where one of these proves it:

1. the object displays it: it is a label, whose text is read and is the same;
2. it is what the labels display, one after the other, that the app names the object after;
3. it is made of the names told in the object, one after the other;
4. it is the name of what the object is right in, and told of that, as the button in a `GtkMenuButton`
   has the name of that;
5. it is its author's word: the object's role is one that GTK 4 never names from what is in it, the app
   names it after nothing, and the name is the same when it is read again after that.

The steps by which GTK 4 puts another object's text into a name, as its source numbers them, and what
covers each. The rows of the test `a_gtk_name_is_told_only_with_a_proof` are of them:

| Step | Where the text comes from | Told by |
|---|---|---|
| before 2 | the object is the button in a drop-down, a menu, colour, font or scale button, or a part of a print option, which only GTK's own print dialog makes: its name is that of what it is in (`is_nested_button`) | 4; and a toggle button by 5, only by the role and the relations of what it is in |
| 2.B | a label that it is named after | 2 |
| 2.B, 2.E | a text field that it is named after | nothing: a field is no label |
| 2.B, 2.E | a slider or another number that it is named after | nothing |
| 2.B, 2.F | a box, a row, a menu button or itself that it is named after: all that is in that | 3, or nothing |
| 2.B, 2.C | a label without text that it is named after: then what is in that label's popover | nothing: the label displays no such text |
| 2.B | something that is gone by now: the app still says that there was one | nothing, or 3 |
| 2.C | the name that its author gave it | 5 for the roles there, 1 for a label; for a button only if it is also displayed |
| 2.C | the name that an author gave to what is in it | 3 |
| 2.E | a text field or a number in it | nothing: what is told in it does not make up the name |
| 2.F | what is in it, listed, unlisted or in its popover | 3, or nothing; of a tab, a row of a table and its cell the names that are told in it, without the rest |
| 2.F | what is in a label without text | nothing: the label displays none |
| 2.I | its tooltip, or that of something in it | 5, or the description |

- **Why no order of the reads defeats them.** In 1 to 4 the name is, letter for letter but for spaces,
  text that is displayed or told of another object. So telling it tells nothing more, whenever each of
  them was read; a field that changes in between can only make them differ, and then nothing is told.
  5 compares nothing, so it rests on what cannot change: a role stays what it is for as long as an
  object is on the bus, and of those roles GTK 4 takes a name from other objects only through a
  relation. The name is read, then the relations, then the name again. Emptying, hiding or removing a
  field takes no relation away. An app that takes one away while it is asked has another name by the
  third answer. One that also gives it back before that answer defeats 5: it is the one order that does.
- **What is told in place of a name that nothing proves**, the first of these that there is:
  - the text of the labels that the app names it after, which they display;
  - its `Description`: GTK 4 makes it of descriptions and tooltips and never of a field's text (step 2.E
    is for names alone). It takes those of what is in the object before its own tooltip, so while
    something else in the object can have the focus, as an item of an open menu can, nothing is told: a
    menu button would be called by its item;
  - of a tab, a row of a table and its cell, the names that are told in it, one after the other: a tab
    with the word "First" and a button to close it is "First", and not "First Close tab". It says
    nothing that the words in it do not say.

  A window has no second name: its title is empty then.
- libadwaita names objects after their own title labels (rows, tabs, banners, status pages), which 2
  proves, and three things after more than that: the first button of an `AdwSplitButton` after the
  whole of it, an open popover included, and the text of an `AdwSpinRow` and the arrow of an
  `AdwExpanderRow` after their row (1.5.0 and 1.9.0). The names that it and GTK give of their own
  accord are titles, labels and tooltips, never a field's text.
- Chromium makes names of the dots, whose number is the length. A row of one mask character is told as a
  single one, in every name.
- What is in a field that hides its text has no name in any app, and neither has an object that hides
  its text and has no text field's role.

**The other toolkits** put a field's text into the names of two roles alone. 1 and 2 above count for
these too, and beside them:

6. for a combo box: the field right in it displays the name or, where it has no field, an item in its
   list is called so;
7. for a text field: it displays the name itself.

| Toolkit | Where a name can have a field's text | Told by |
|---|---|---|
| Qt widgets (5.15.2 to 6.10.1) | an editable `QComboBox` is named by what is in its line edit, hidden or not, and any other by its chosen item (`QAccessibleComboBox::text`); no other widget is | 6 |
| GTK 3 (3.24.49) | a `GtkComboBox` without a name of its own by the first text of its chosen row (`gtk_combo_box_accessible_get_name`), and a hidden entry can hold the same | 6 |
| LibreOffice (26.2.7), which says `Qt` where Qt draws it and `gtk` where GTK does | a field that has no label and no quick help by its text, a password field too (`Window::getDefaultAccessibleName`), as seen where Qt draws it; GTK 3 drew the same dialog with fields of its own, without a name | 7 |
| Chromium, Firefox, WebKitGTK | what is in a page's object, or what that is named after: of a hidden field the dots, but Chromium takes the text itself of a password field that it does not draw (`AXNodeObject::GetValueForControl`) | told as it is, which is a limit |
| one that nobody knows | taken to be as GTK 3 and LibreOffice | 6 and 7 |
| an app that does not say what it is made with | all of the above | a field by 1, 2 or 7; anything else by what counts in GTK 4, and a combo box by 6 beside it |

A label of Qt serves no `Text`, so it counts for 2 by its name, which in Qt is what it displays without
the markup. It does so only in an app whose names of labels need no proof, and only if the label serves
no `Text` at all, as one that has it and hides it does not display its name.

- **Why no order of the reads defeats 6.** The name is text that a field displays, or that an item in the
  list says is its own. As in 1 to 4 the two are compared, so nothing is told that is not told there. That
  no field was found proves nothing, and it counted here at first: a combo box that lost its field and
  got it back every millisecond was then still told by the hidden text, in 11 of 600 answers. A field that
  is found decides alone, so the hidden "Red" of a combo box is not told because the list has a "Red".
- **Why no order of them defeats 7**, for the same reason: the name is compared with a text that the
  field displays. 7 first asked whether the field hid nothing and whether its name was the same twice,
  and compared nothing. Read by that rule, a real Qt window whose fields were hidden and shown every
  millisecond still told "hunter2", in 29 of 300 trees and 34 of 300 refreshes. Nothing but a label tells
  the author's word for a field from the text in it, so a field that only its author names is told by
  its description, or without a name.
- **A text is told only if the field displays it after it was read.** The dots were looked for first and
  the text was read then, so a field that hid itself in between gave its text. Now the line with the
  text's last character is asked for with `GetStringAtOffset` after the read, and has to be the same;
  only then, and if the role is still no password field's, is the text told. A one-line field is one line
  there, so all of it is compared. What is told was displayed a moment after it was read, whatever the
  field did in between. The marked text has the same check.
- **The length of a hidden text is told by no order either.** GTK 4.18 and later answer `GetText` with the
  dots, so a field that hid itself after it was looked at gave a row of them, which it does display. To
  look once more would only move that moment. So the answer itself is looked at: a row of one mask, with
  at most one other character in it, as the one just typed, is no text, and neither is a row of any other
  one symbol, which can be a mask of the app's own choice.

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
- **The items of a GTK 4 menu have no name** (#112), in 4.14.5 as measured and in 4.22.2 by its source.
  Each is named after a label of the role `presentation`, which GTK gives no name, so `Name` is empty,
  before this rule and with it: they are told as `MenuItem click`. The label still says its text by
  `GetText` ("Open..." in a menu made for this). So the adapter could tell an item by what the label
  that it is named after displays, which is 2 above. It is not built.
- **`Automation::find`** is called by nothing, on any system: the server finds elements in the tree.
  Linux refuses it, and it could go from the trait (WP0).

## Surprises

- GTK 4 never says `ENABLED`, only `SENSITIVE` (`collect_states` in `gtk/a11y/gtkatspicontext.c`), so a
  rule that asks for both, as this piece was meant to have, leaves every GTK 4 button without a press.
  So `SENSITIVE` alone is asked for. Qt, Chromium and Firefox say both or neither. GTK 3 parts the two
  for a half ticked button, which can be pressed, and for the icon in an entry that cannot be activated
  (`gtktogglebuttonaccessible.c` and `gtkentryaccessible.c` in `gtk/a11y/`, 3.24.49). That icon gives
  its action no name while that is so, so it is offered no press either.
- `GetActions` gives GTK 4's names translated and leaves out the actions that are off, so its places are
  not those of `DoAction`. `GetName` is translated by no toolkit that was read.
- Every cell of a GTK 3 tree has the action `expand or contract`, also one that has nothing in it.
- Chromium and Firefox call a press on something else's behalf `clickAncestor`.
- GTK 4.14's `GetText` gives every program on the bus the text that a password field holds, and since
  4.18 it gives the dots (`gtk_text_accessible_text_get_contents` in `gtk/gtktext.c`). The names that
  both make hold the text (`gtk_editable_get_text` in `gtk/gtkatcontext.c`).
- Qt before 6.5 has no `GetStringAtOffset` (Ubuntu 24.04 has 6.4.2), so nothing says there what a field
  displays. Its fields count as hidden, as before this, and an editable combo box has no name.
- GTK 3 calls itself `gtk` where GTK 4 says `GTK`. LibreOffice says what its window is drawn with: `Qt`
  with its Qt 5 and Qt 6 plugins, which KDE's desktop gives it, and `gtk` with its GTK 3 plugin, seen
  with 26.2.7.
- Qt's labels serve no `Text`, and Qt names a field after its label by the label's raw text: "<b>Code</b>
  word", where the label itself is called "Code word". The field is told by that now.
- Chromium says with the attribute `name-from` how it came by a name, but not from which object: a name
  that comes from something that it does not draw has no relation on the bus. So has the name that every
  check box and radio button of a page gets from its `<label>`, whose words are in no other object.
- Qt's `offscreen` platform puts nothing on the accessibility bus, so Qt was read under weston.
- GTK 4 answers an empty `Description` where the tooltip is the name itself, so that a button with an
  icon and a tooltip has nothing beside the name to be told by.
- GTK 4.14.5 gives every `GtkPasswordEntry` the AT-SPI role `password text` and every
  `GtkScrolledWindow` `scroll pane`, whatever the role is that its author chose, so these two numbers say
  nothing of how the name was made.
- zenity's whole tree is on the bus under weston without a seat, and without accessibility turned on.

## Decisions to record

- What a control's actions do is told only for names that a toolkit's source shows. The cost is an app
  with names of its own, whose controls are told without a press.
- A text field's `activate`, which is Enter in it, is not told, since the server asks for no yes before
  a press on an `Edit`.
- Every list, tree and table is told as one that can have more rows, also where all are there.
- A name of a GTK 4 app is told only with a proof of what it is, and the text is not searched for in it:
  that would mean reading it. The cost is under Measured: 7 names of 200 in eleven ordinary windows.
- A text field of any app but GTK 4's and the browsers' has only a name that it or its label displays. The
  cost: one that only its author names, as `QWidget::setAccessibleName` does, is told by its description
  or without a name. Only LibreOffice is known to name a field by what is in it, but it says `Qt` or
  `gtk` like every other app of those, so its fields cannot be told from theirs.
- A tab, a row of a table and its cell whose name nothing proves go by the names told in them. Other
  objects do not: a button, a box or a menu that lost its name would be called by a part of it.
- A text that is one row of a symbol is not told, as a mask is one. The cost: a field that holds "--" or
  "..." and nothing else has no value, and so has one with a single mask and one other character ("*a");
  of a marked text the same, a single "*" too.
- A button without words is told without its name, unless the app describes it: then by that. Its name is
  its tooltip or its author's word, and nothing on the bus tells that from the text of a password field
  in it that is in no list. Both have the role, no relation and no word in them, and GTK leaves the
  description empty for both. So the harmless name goes with the harmful one. Its role and its action are
  told, and with 4.22.2, but not 4.14.5, the id that its author gave it. The icon's own name is not on
  the bus.
- A combo box of an app that is neither GTK 4's nor a browser is told by its name only if a label or the
  field in it displays that or an item in its list is called so. The cost: one that has no chosen item,
  whose name is its author's word, or whose item is not among the first 256 has no name. Its description
  is told then, and the field in it.
- A text is told only if its field displays it once it was read. The cost: a field with a mask of its
  app's own choice has no value, and one whose text changes as it is read, or into which an input method
  is composing, can be refused for that moment.
- The desktop server's `crates/eileen-desktop/src/backend.rs` takes Linux's `Automation`, and
  `tree.rs` prints no place that nobody knows. Both are WP5's.

All eleven are WP10's choices, merged under the owner's word of 2026-12-20 that an amendment may merge
once its checks pass; not an owner decision, and open to the owner's word.

## Measured, and not yet verified

- **LibreOffice 26.2.7** (the official package, unpacked and not installed) drawn by Qt 6.12.1, on
  2026-12-28 under weston: Writer's "Protect" dialog with "s3cr3t hunter2" in its Confirm field, put
  there through `EditableText`. d6704e6e5 told the field by that text in 5 of 5 trees. Now none of 5 has
  it, and the field is "Re-enter the password.", its description. The other field was "Password" and is
  "Type a password. A password is case sensitive.", though the box that both are in is still "Password".
  All other names of the app's three windows, 273 of 275, are the same, letter for letter. Drawn by GTK
  3.24.41 the same windows are told as before, all 204 lines with a name, and the field has no name on
  the bus either. A reader of this change saw the field named by its text under Qt 5 in Calc, where it
  could not be read here: with Qt 5 nothing of the app came onto the private bus.
- **Qt 6.12.1**, a window made for this whose five fields and two combo boxes hide, show, empty and
  refill what they hold every 1, 4 or 7 ms, and are named by it, as LibreOffice's fields and Qt's combo
  boxes are, each read 100 times, twice over: none of 600 trees and 600 refreshes has the text, and none
  of 600 answers of `states` a row of dots. d6704e6e5 had the text in 180 of 180 trees, and a row in 2
  of 60 at 1 ms. The window and the test that read it are not kept.
- What it costs, by the same two builds: a sign-in window of Qt lost "Pin", of a hidden field, and
  "Search", of a shown one, both their authors' words, and tells another by its tooltip ("The key of the
  safe" for "Key"); the fields with labels keep their names. One of GTK 3.24.41 lost "Address" and the
  "Search" of a `GtkSearchEntry`, whose icon is still told as "edit-find-symbolic", and tells "Street" by
  its tooltip. Ten dialogs of zenity are the same, letter for letter. In time nothing shows: 40 calls of
  the program, debug builds, take 27 to 29 ms each for the Qt window, and 27 to 28 before; for the
  window of GTK 4 below 152 ms, and 146 to 147.
- **GTK 4.14.5**, a window with a `GtkNotebook` and a `GtkColumnView`: two tabs with a word and a close
  button, a tab with a word and a password field, and the cells and rows of a column with a button had
  no name, and are "First", "Second", "Sign in", "Use Red" and "Red Use Red" now. All other names stayed.
- **Chromium 140** (Electron 38.2.0): a button and a check box that are named, by `aria-labelledby`,
  after a password field with `display: none` are called by what it holds, "hunter2", on the bus and in
  the tree, and so is a button that holds something named after it. Of a password field that is drawn
  there are only the dots. This is not closed. By the bus such a name is like that of every check box
  with a `<label>` (Surprises), so a rule that drops the one drops the other, and with it what a form
  asks for.
- What the rule for names costs in names, on 2026-12-28 on GTK 4.14.5 and libadwaita 1.5.0 (Ubuntu
  24.04's packages, unpacked and not installed, weston's headless backend), each window read in the same
  moment by this build and by the one before the rule:

  | Window | Names before | Now | Not told any more |
  |---|---|---|---|
  | zenity's question, list, form with a calendar, password, scale and colour dialogs | 89 | 89 | |
  | zenity's file chooser | 19 | 18 | "Grid View" |
  | libadwaita's demo | 39 | 37 | "Main Menu", of the menu button and the button in it |
  | Calculator | 31 | 29 | the same |
  | Disk Usage | 11 | 9 | the same |
  | Text Editor | 11 | 11 | |

  Lists with their rows and headers, and the buttons of a dialog, lost nothing. The items of a menu
  have no name before or after (Findings). In a header bar the buttons with an icon are told by their
  description where there is one: "Close the window" in place of "Close", and Text Editor's "New Tab",
  "View Options" and "Main Menu". A window made in Python with one of nearly every control of
  GTK 4 and libadwaita keeps 50 of 60: gone are the eye of a password row, a check box that only an
  accessible label names, the menu halves of two `AdwSplitButton`s, two buttons with an icon, and a menu
  button with one; toggle buttons with an icon, switches, fields, drop-downs, tabs and all that has a
  label are told. No window's title was lost.
- What it keeps back: a window of labels without text over popovers, buttons with an icon, menu buttons,
  a toggle button, fields and a window's title, each of them named by a password field's text, and the
  fields filled, emptied and hidden every 1, 4 or 7 ms while it was read. Before the rule 80 of 80
  window lists and 80 of 80 trees had the text, in three runs, in some six names each. Now none of 240
  and 240 has it.
- What the rule for combo boxes and for texts keeps back, on 2026-12-28, by 18ed49117 and by this build:
  windows made in Python for it and not kept, on a private session bus under weston's headless backend,
  with PyQt6 on Qt 6.4.2 (Ubuntu 24.04's packages) and 6.12.1 (PyPI's), and with GTK 3.24.41 and 4.14.5,
  the packages unpacked and not installed.
  - Still, five of Qt's combo boxes with a field that hides "hunter2", and one of GTK 3's, were called so
    in every tree and every `refresh`; now none is.
  - Qt, a combo box whose field is hidden and shown, taken away and given back, or emptied and filled,
    every 1, 4 or 7 ms: before, 13 to 108 of 150 trees and 48 to 113 of 150 refreshes had the text, by the
    case. Now none of 300 each in any of the 18 runs.
  - GTK 4.14.5, `states` of a field that is emptied, hidden and filled every 1, 4 or 7 ms: 383, 2 and 38
    of 1,000 answers had the text or a part of it; now none of 3,000. What it displays in between is told
    less often: 11 times of 1,000 and not 139 at 4 ms.
- What it costs in names: the same windows of Qt and GTK 3 keep every name of a button, a label, a field
  that is shown and a combo box that goes by its chosen item. Lost are "Street", of an empty editable
  combo box, and "Kind", "Colour" and "Size", of three others, which are their authors' words; "Key", of
  a hidden entry of GTK 3; and with Qt 6.4.2 "Berlin", of an editable one. Ten dialogs of zenity are told
  as before, letter for letter: question, entry, password, forms, list, text, scale, file chooser, colour
  and calendar.
- What it costs in time, debug builds, 40 trees each: Qt's window of 27 objects 16 ms, and 11 before;
  GTK 3's of 19 objects 9.7 ms, and 7.4; GTK 4's of 47 objects 67 ms, and 62; zenity's list of 276 objects
  319 ms, and 305. A combo box whose item is the hundredth takes 30 ms more in Qt, and one that is looked
  for in vain 80 ms, which is why only 256 items are asked.
- What the first rule costs in time, debug builds: a call of the program for the tree of the window with
  one of nearly every control takes 232 to 255 ms, and 208 to 214 before; zenity's list of 400 rows 110
  ms, and 95 to 97; the window list as long as before. In a fake GTK 4 app of 200, 1,000 and 2,000
  objects, a quarter of them fields named after a label, a quarter labels and a quarter buttons, the
  tree takes 80 to 140, 387 to 510 and 810 to 1,069 ms, and 75 to 114, 330 to 431 and 673 to 742 before,
  seven runs each or more, with a program running on the graphics card beside it. The times below are
  from before any rule for names.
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
  puts it into names was read in its source, and seen with the fake app and in the windows made for it.
- With 24 busy loops on the machine the tests of the tree and the client passed 3 times of 3, before the
  rule for names; that was not done again with it. The crate's 131 tests take 6 s.
- Not seen on a GNOME 50 desktop: any of it. So not checked are how much of Ubuntu's own apps, of
  Firefox, Chrome and Qt apps comes within the limits and the time, what their controls call their
  actions, and how they mark what is out of sight.
- Known limits of the rule for names. An app that itself takes away what it names an object after and
  gives it back, both between two answers, could have a name of it told (5); GTK and libadwaita do not.
  A page in Chromium, or in an app made with it, that names something after a password field which it does
  not draw has what that holds in a name. An app that puts what was typed into a combo box's
  list, as Qt does on Enter, says it there itself. A toolkit that nobody knows may make names in ways of
  its own. The description can be the tooltip of something in the object that cannot have the focus,
  such as a label in a popover without controls. GTK 4.22 can also speak through AccessKit, when it is
  told to by the environment (`GTK_A11Y`); how names are made there was not looked at. Of
  `gtk4-widget-factory` nothing is known: it ends under weston with a protocol error.
- A field whose app gives it a mask of its own (`invisible-char`) is not known for one, as
  `Atspi::hides_text` says. Its text is in no name and, since it does not display that, in no value, but
  it is told without `password`. If that mask is a letter or a digit, or a character just typed stands
  beside it, GTK 4.18 and later give the row as its text, and so its length.
- An empty field with the role `text`, as GTK 4.14 gives a password entry, is told as no password field
  until something is typed in it. Qt drops the states of what has scrolled away, so it is not told, and
  the window says that something is out of sight.
