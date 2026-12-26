# What the neutral half of desktop control settled

2026-12-25, from WP5. Its neutral half is built and merged (#969 to #1109, and #1218), and each part
began with how other projects solve it. [WP5-desktop.md](../wp/WP5-desktop.md) has the sources and
the reasons. Where the plan said something else, or nothing, it now says what was built.

- Section 0: the parts of WP5, WP6 and WP8 that need neither the owner's PC nor a live run are built
  ahead of slice S1, as the owner said on 2026-12-24.
- Section 2.1 rule 2: an app that hangs is left alone for longer each time. The sidecar restarts
  only when three apps or 32 calls never answered. After three abandoned threads, as before, one
  frozen app and a model that asks again would have used up all its restarts.
- Section 2.5: an approval of a desktop action is bound to the element as section 2.6 now knows it,
  and no longer to a hash of its rectangle. Every scroll changes the rectangle, and what matters,
  the request that stands above `Approve`, it did not cover.
- Section 2.6: a call names an element by the read that its index is from, and the server refuses
  one when something that it was chosen by is gone from the window. Speech that begins during the
  400 ms before an input holds the input back until it is known to be meant for someone else.
- Section 2.6, when a job borrows the screen: Eileen also asks while the user presents, records or
  watches something in full screen, does not ask again after a no until the user speaks to that
  job, and moves nothing any more once the user has taken the mouse or the keyboard back.
- Section 2.6, copied text: more marks keep it private, and an answer says when it holds only part
  of the selection.
- Section 2.10 rule 8: neither the index nor a threshold of similarity decides which element a
  recorded step finds after an app update. All that is known of it has to agree.
- Section 3.3.9 has the desktop structs as they are in the contracts, and section 3.4 a method that
  reads a few elements again, `Automation::refresh`.
- Section 7: what a browser's address bar can and cannot tell. The question stays open.

Decisions D21 and D40 stay as they are.
