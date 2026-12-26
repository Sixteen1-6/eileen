# A small model judges speech without the name

`amend/unnamed-speech`, 2026-12-26, from WP1 and WP4. On the first live run the owner had to say
Eileen's name for nearly everything, and chose that in quiet it should not be needed. They then asked
for a small model that decides first, so that Claude is not asked about all the talk in a room.
Decision D113 has the reasons and what was declined.

- **Section 2.8**, the addressee gate: rule 6 asks the judge about what rules 1 to 5 leave. The new
  paragraph "Speech without the name" says when it is asked, what it reads, how long the core waits,
  what happens without it, the setting and the bar for the model. Sections E1, E16, 2.2 and 2.3 say
  the same in short.
- **Section 2.8, the speaker gate**: once on, it greys another voice in all unnamed speech, and judged
  turns do not count toward turning it on. **Section 2.2, step 6**: no earcon for words the judge was
  not sure about. **Section 2.11**: the setting is safety-relevant.
- **Section 2.12**: which words reach the brain's vendor, and which lines stay in memory for the judge.
- **Section 2.2, step 1, and `ActivityEvent::OtherAudio`**: on macOS the two signals about other
  programs come from Core Audio's list of programs, as built in #1486 and #1545.
- **Section 3.3.3**: `VoiceEvent::Judge` and `Judged`, `SpeechCmd::Judge`, and their types.
  **Section 3.3.6**: `Indicators.name_needed`. **Section 3.3.11**: `conversation.unnamed`.
- **Sections 2.16, 4.2, 4.3 and 4.4**: the model's row, its share of the time and its memory.
- **Section 3.3.16**: how the two events are replayed. **ROADMAP.md**: the gate's part of the voice loop.
- **Section 4.7**: invariant 20. **Sections 6.3 and 6.6**: acceptance 18 of WP1 and 16 of WP4.
  **Section 7**: the limit that goes by words, not by voice.

Contract change: the types above, all new. Decision D113 amends D42, D51 and D67.
