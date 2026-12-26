# Why Eileen has no voice

`wp10/voice-missing-line`, 2026-12-25, from WP10. A speech process whose voice's model is missing,
does not load or stops working goes on listening, and replies are only shown. Only its log said why,
and it has no exit code to say it with, since it does not end.

- Section 3.3.3: `VoiceEvent` gains `VoiceLost { why }`, with the reasons in `VoiceLoss`.
- Section 3.3.4: `UserErrorKind` gains `VoiceLost`.
- Section 3.3.7: when the speech process sends it, at most once in its life, and what the core does
  with it.

Contract change: `speech` and `bus`, both additions. No decision changes.
