# wp10/capture-own-identity

## Progress

- `wp10/capture-own-identity` (amendment: WP10's own crates, and a stand-in server in the tests of
  WP4's `eileen-audio`): what the user sets on Eileen's microphone or its loopback in a mixer stays
  with that stream, and a microphone that the server puts on a sink's monitor is no microphone. The
  client's `RecordSpec` says which of the two a stream is (`RecordIdentity`): the loopback has an
  `application.id` of its own, `eileen.loopback`, and the name "Echo cancellation" in a mixer, and
  the microphone keeps what it had, known by `application.name` "Eileen" and named "Recording", so a
  choice already saved for it holds. The decoder of `CREATE_RECORD_STREAM`'s reply reads on to the
  source's name, which `RecordStream::source` gives. `CaptureStream::microphone` compares it with
  the default source it had looked up, looks it up when it is another, on a connection of its own
  and within the one deadline, and answers `NotFound` for a sink's monitor, with the corked stream
  deleted and never started. Another microphone, one the user chose, opens. A source the reply does
  not name passes on the check of the default alone. The common open asks the server nothing more.
  Tests: five in `eileen-audio-linux::it::streams` and three in
  `eileen-audioserver-linux::it::record`, against the fake servers, and one seed more for
  `audioserver_packet`, whose entry checks the new field. It advances BUILD.md 6.12 acceptance 3 by
  what the slice's microphone and barge-in need, that Eileen does not hear its own voice as the
  user's and that a mute of the echo reference does not deafen it, on no real desktop yet. The
  choices, the identity on the loopback alone and an unnamed source kept, are WP10's, merged under
  the owner's word of 2026-12-20 that an amendment may merge once its checks pass; not an owner
  decision, and open to the owner's word.

## Surprises

- A server keeps what a user sets on a stream, and takes two streams of one client for the same one.
  PulseAudio 17.0's `module-stream-restore` (`pa_proplist_get_stream_group`) and WirePlumber's
  stream state (0.4.17's `findSuitableKey` in `restore-stream.lua`, 0.5.13's `formKey` in
  `state-stream.lua`) save a stream's source, volume and mute under the first of `media.role`,
  `application.id`, `application.name` and `media.name` it has, and give them to the next stream
  with the same. A stream's own properties come before its client's (`pa_source_output_new` merges
  the client's in with `PA_UPDATE_MERGE`; `pipewire-pulse` starts from a copy of them). Eileen's two
  record streams had `application.name` alone, so a mute of the loopback was saved for the
  microphone, and so was a move of it onto another sink's monitor. Only the microphone could be put
  there, since all three leave a stream that names its source where it asked to be. Read in the
  sources, not seen on a server.
- `state.restore-target` would not do in place of an identity. It drops the user's own choices, and
  0.4.17, Ubuntu 24.04's, compares it with a Lua boolean, which a client's property, a string, never
  equals.
- `pipewire-pulse` 1.0.5 to 1.6.2 answers a record stream's creation only once the stream is linked,
  so its reply names the source a restored target gave (`reply_create_stream`). It names none, with
  an invalid index and the null string, in one case: the stream is linked to another app's playback
  stream (`pw_manager_object_is_recordable`) that itself plays on no sink. No choice made among the
  sources in a mixer leads there.

## Measured, and not yet verified

- Not yet verified, on `pipewire-pulse` with WirePlumber and on PulseAudio: that a mute and a move
  of the loopback's row in a mixer are no longer given to the microphone, and that a monitor chosen
  for the microphone's row gives `NotFound` at the next open. It takes a server of the test's own,
  or the desktop lane's audio session tests (`wp10/audio-session-tests`, #793), since on this
  machine it would change what the user's own server has saved and could open their microphone.
- Not checked: a loopback whose sink goes between its lookup and its creation, which
  `pipewire-pulse` could link to the default source, a microphone. PulseAudio refuses a stream on a
  source it does not have.
