# Echo the reference explains is not barge-in

`amend/energy-echo-guard`, 2026-12-24, for WP4. The energy barge-in fallback's rule (section 2.8)
gains one condition: a window counts as speech only if the microphone or the echo-cancelled
signal stands at least 3 dB over the echo the reference explains, the reference's level plus an
echo gain that `eileen-audio` learns from windows a converged AEC3 took 20 dB or more from. Over
music, a loud attack can knock AEC3's linear filter off for about a second while AEC3 still
counts it usable, and its suppressor then passes the echo nearly whole, so the old 6 dB test took
the music for a voice (#316). A command over sound the PC plays still raises its onset in time,
as `eileen-audio`'s command tests check. No contract change.
