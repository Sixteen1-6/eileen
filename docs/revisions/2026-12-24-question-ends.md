# Every question to the brain ends

`amend/question-ends`, 2026-12-24, for `wp1/question-ends`, which builds the check. No rule of the
plan said that a question must end, so a core that lost one was noticed only by a test that looked
for just that.

- Section 4.7 gains invariant 19. It has no time limit of its own: what the simulated parts still
  have to send is in a queue that the check can read, so it knows as a question is sent whether that
  question will end. WP1's acceptance 1 asks for it as well.
- Section 2.3, "Turn output", says what happens when a model ends its turn with no text, or with
  nothing that a voice can say. Eileen was silent then.
- Section 2.2, step 6, says what shows that a question was taken while Eileen cannot speak. A
  question typed while she was muted had no earcon, and an older answer could stay on the HUD's line
  as if it were the new one's.

No contract changes, and no decision does.
