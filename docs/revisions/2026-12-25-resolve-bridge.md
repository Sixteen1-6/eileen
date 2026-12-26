# What the Resolve bridge settled

`claude/project-thread-glax4u`, 2026-12-25, from WP6. Eileen's side of the bridge to DaVinci
Resolve, the gate in front of it and the watch over a render are built (#1054, #1072, #1091 and
#1117), each after reading how other projects drive Resolve. [WP6-apps.md](../wp/WP6-apps.md) has
the sources and the reasons. The script beside Resolve, the sidecar that starts it and the undo are
still to come. None of it has met a real Resolve: step 0 of section 6.8 does that on the owner's
PC. Where the plan said something else, or nothing, it now says what these need.

- Section 2.7, the line protocol: the script begins with `{"ready":1}`, and an error has a code.
  One request is on its way at a time and eight wait at most. One that ends on its way may still be
  carried out, so it is not sent again.
- Section 2.7, what counts: Resolve says yes to things that it does not do, so a change counts only
  when the reply shows it.
- Sections 2.7 and 3.3.9, an op about a clip names it. The edit then goes to the clip that the user
  said yes to, and its undo to the same one, wherever the playhead is by then.
- Sections 2.7, 2.10 and 3.3.9, times: the plan did not say whose seconds an offset has, nor from
  where they count. They are the timecode's, and on a timeline with a leader they count from the
  hour after it. What the user says is what Resolve's window shows. "Go to 15:30" ends where it
  shows 15:30, which by a clock would be 22 frames earlier at 23.976. "1:15:30" ends where it shows
  1:15:30, also when the timeline is long enough to have that time counted from its start.
  Acceptance 1 of section 6.8 has all three now.
- Section 2.7, reaching Resolve: silence has several causes. How long Resolve has been open,
  whether it has answered before and what its settings say tell them apart, so nobody is told to
  close a Resolve that is still starting.
- Sections 2.7 and 3.3.9, undo: the tier of an edit is decided before the call, so it goes by what
  the same job has read or done. Of several Fusion compositions Resolve cannot say which one is in
  use, so an import is tier 1 only once the job has read that the clip has one at most, and
  `LoadFusionComp` is tier 2. `LoadVersion` is tier 1 once the job has read which version is
  current, and `DeleteFusionComp` for what the job itself imported. A DRX replaces the whole grade,
  so it goes only to a version that was added for it, and only on a clip that the user says has no
  look of its own.
- Sections 2.5 and 3.3.9, renders: one is done when Resolve has left the job and shows how long it
  took. A file that is there is replaced only when that was asked for.
- Section 3.3.9, `LoadProject`: tier 1 once the job has read that none of the user's projects is
  open, and tier 2 otherwise. The plan had tier 2 for unsaved changes, but Resolve cannot say
  whether there are any, and the bridge saves the open project before it opens the next.
- Section 2.10: the recipe for a sharper face reads which clip it is about before it asks the user,
  and before each edit what makes that edit tier 1. It looks for the new composition among the
  names, since the current one is not always known. The two templates have the contract's name,
  `sharpen`.
- Section 1, story E7: an edit that did not help enough is taken back before the second try.
- Sections 3.3.3 and 3.4 name what comes with the wiring: a render's end in place of `ok`, and for
  how long an app has run. Section 6.8 has more for step 0 to measure.

Contract change: `tools/apps`, which is provisional. Nothing answers these ops yet. Resolve's part
of it is in a file of its own now.

- The eight ops about a clip take its id as `item`: `Versions`, `FusionComps`, `AddVersion`,
  `LoadVersion`, `ImportFusionComp`, `LoadFusionComp`, `DeleteFusionComp` and `ApplyDrx`. The
  results of `CurrentItem`, `ImportFusionComp` and `AddVersion` give it.
- `ApplyDrx` also takes the version. `ExportStill` can take a time, and `RenderStatus` a render
  job. `RenderStart` takes `overwrite`, which is false when it is left out.
- `ImportFusionCompOutput` lists all the compositions that were there before, in place of one.
  `AddVersionOutput` always has the version before. The page and the playhead of
  `TimelineInfoOutput` may be missing, and it has the times of the timeline's start and end.
- `Goto` and `MarkerAdd` have `as_shown`, for a time that is said as the window shows it. Both
  answer with the place, its time, and the other one that the user may have meant when there are
  two. `ExportStillOutput` has the timecode.
- `Hello`, `ProjectsRecent`, `LoadProject`, `OpenPage` and `LoadVersion` have result types now,
  since the recipe or an undo reads them.

No decision changes.
