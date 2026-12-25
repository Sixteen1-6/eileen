# What counts as a sharper face

`claude/project-thread-glax4u`, 2026-12-25, from WP6. When Eileen has made a face less blurry, it
measures the face again, and says so only when the number has risen by 15 percent. For that number
the plan took the variance of the Laplacian inside the face's box, as programs do that look for
blurry pictures. That goes by contrast and grain as much as by blur. On 1,566 blurry pictures it
rose by 15 percent in 98 of 100 cases with a tenth more contrast, and in 99 with nothing but
sharper grain. The number below does so in 0 and 3 of 100, and in 97 of 100 that were sharpened.
[WP6-apps.md](../wp/WP6-apps.md) has the programs that were read, the trials and the limits.

- Section 2.7, "Face and sharpness": the number is how much fine detail a face has for its coarse
  detail, so contrast and most changes of light drop out. The face is averaged down to cells first,
  and what grain adds that differs from cell to cell is taken off. Only the middle of the face
  counts, away from the background and from the edge of the edit's mask.
- Section 2.7: there is no number for a face of fewer than 32 pixels, for one that is mostly past
  the still's edge, and for one without detail, as on a black frame or an even gradient. As a
  baseline of 0, a black frame would let everything pass. Without a number before the edit the job
  goes on without the check, and its report asks the user whether the edit helped. Without one
  after it, the edit has taken the face's detail away, and it is taken back.
- Section 2.7, the Fusion route: the mask is at least as large as the face's box, since more light
  inside a smaller one would count as sharper. The edit is an unsharp mask with a radius of 3
  percent of the box's width. A filter over a pixel or two would sharpen little but the grain of a
  large face. The spike of section 6.8 also finds out what that size is in Fusion.
- Section 2.10: a face that cannot be measured before the edit ends the replay, and the worker that
  takes over goes on without the check. The skill needs no repair for it.
- Section 1, story E7, points to section 2.7 for what sharpness is, and sections 4.1 and 6.8 no
  longer name the Laplacian. The mark stays at 15 percent. Acceptance 3 of section 6.8 also has
  changes that must not count.

Contract change: only the words that describe `ImageOp::Sharpness` and `SharpnessOutput`, in
`tools/apps`, which is provisional.

No decision changes.
