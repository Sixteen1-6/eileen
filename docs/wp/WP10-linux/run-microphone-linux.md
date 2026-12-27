# wp10/run-microphone-linux

## Progress

- `wp10/run-microphone-linux` (amendment to WP2's `eileen-cli`, whose `wiring::sound` leaves
  Linux's arm to WP10): a normal `eileen run` on Linux, one with no flag for tests, captures from
  `eileen_audio::microphone()`, the default microphone, which `wp10/audio-linux-host` built and no
  run was given. Linux's `devices` makes it beside the speakers of `wp10/run-speakers-linux`, and
  making it opens nothing: the audio component does, when it starts, and in a run started with
  `--muted` only an unmute does. What holds a mute, waits for a device, opens it again and tells the
  user is the neutral code of the owner's #889 and #890, and a source that is a sink's monitor is
  `wp10/capture-own-identity`'s, so nothing is added for them here.
  - A user whose microphone does not work is sent to "the desktop's sound settings", where it was
    "the desktop's privacy settings". Eileen connects to the audio server's own socket, so no portal
    or privacy switch is known to refuse her.
  - The choice, that a normal Linux run opens the microphone before anything listens to it, is
    WP10's, merged under the owner's word of 2026-12-20 that an amendment may merge once its checks
    pass; not an owner decision, and open to the owner's word. The speech process listens since
    #1005, once `eileen-speech setup` has fetched its models. Until then the run opens the
    microphone, and lights the desktop's indicator, as seen on Ubuntu 26.04.1
    ([real-speech-record.md](real-speech-record.md)), with nothing listening. The component
    keeps at most the last 180 s of sound in memory for a speech process to take, writes none of it
    to disk, and drops it at a mute. Once those 180 s are full, the run logs one `channel.full`
    warning a second until a mute, and again 180 s after an unmute (Findings, below). #853 held the
    microphone back for having nothing listening; #889 accepted the same on Windows, and WP10
    follows #889 so that both systems behave alike.
  - It merges after `wp10/shown-mute-linux`. Before that one, `LinuxShell::set_tray` counts a mute
    as shown whether or not a tray shows it, so on a desktop with no tray watcher a later press of
    the mute hotkey turns the microphone back on, where BUILD.md section 2.9 has it unmute only
    while the tray shows the core muted. That was harmless while no Linux run had a microphone.
  - Tests, in `eileen-cli::wiring::sound::tests`: `this_system_s_devices_are_made_and_none_opened`
    expects the microphone on Linux too, and
    `a_person_on_linux_is_sent_to_the_sound_settings_and_to_no_privacy_switch` is new. Neither
    starts a device, and no normal run was started.
  - It advances BUILD.md 6.12 acceptance 3 by the microphone in `eileen run`. The slice itself is
    left.

## Findings for other packages

- **A run with nothing listening warns every second once its ring is full** (WP4). With no speech
  connection up, the ring drops its oldest frame for each new one from 180 s on, about 31 a second,
  and `Link::report` (`crates/eileen-audio/src/link.rs`), called every second, logs `channel.full`
  for `audio.speech.ring` each time the count has grown. That is about 3,600 warnings an hour, in
  the log file and on a terminal, whose console shows warnings, and it buries the others. Windows'
  run has it since #889 and Linux's since this change. Read in the code and in the test
  `an_overrun_sets_the_break_flag_on_the_first_frame_written_after_the_gap`, which asserts a report
  each second from 180 s; not seen in a run. Asked of WP4: report the ring's overrun once, or at
  growing intervals, while no speech connection is up. `eileen-audio` is left as it is here.

## Measured, and not yet verified

- Nothing was measured: this machine's microphone is Ayham's own. A normal run has since been seen
  to open a real desktop's microphone, with its indicator
  ([real-speech-record.md](real-speech-record.md)). Not yet verified:
  - the CPU time of the capture stream while nothing listens, beside the open, silent playback
    stream's ([run-speakers-linux.md](run-speakers-linux.md), Measured), against the 2 percent
    BUILD.md section 4.5 gives the whole of `eileen.exe`;
  - a Bluetooth headset's change of profile when its microphone opens, for which `eileen-audio`
    gives the server 5 s to open the stream and 5 s to start it, and the device thread 5 s for its
    first buffer;
  - whether GNOME's microphone switch governs a program outside a sandbox. If it does, the words
    above should name it.
