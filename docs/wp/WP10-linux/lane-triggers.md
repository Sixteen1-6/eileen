# wp10/lane-triggers

## Progress

- `wp10/lane-triggers`, #780 (amendment of BUILD.md section 4.6 and the desktop lane's workflow):
  the Linux desktop lane runs on pull requests that change a `-linux` crate, `.config/nextest.toml`,
  `eileen-supervisor`'s `ipc` (not `win.rs` or `other.rs`), `eileen-runtime`'s `cli.rs` and
  `cli/run`, or `eileen-cli`'s `wiring`, besides the lane itself, where it ran for the lane and a
  `-linux` crate's `tests/session/` alone. The path is the pattern `crates/*-linux/**`, so it takes
  in each `-linux` crate there is, `eileen-audio-linux` and `eileen-audioserver-linux` with their
  session tests of `wp10/audio-session-tests` (#793) among them, and each later one. Session tests
  run their crate's `src/` and include files from its `tests/common/` and `tests/conformance/` by
  `#[path]` (`crates/eileen-shell-linux/tests/session/linux_session/run.rs:21-24`,
  `crates/eileen-apps-linux/tests/session/linux_session.rs:27-41`), and the lane runs the crates'
  own tests in the session too, so a change to a backend alone reached the session only at the next
  scheduled run. Of WP10's 91 pull requests merged from 2026-12-01 to 2026-12-22, 47 changed a
  `-linux` crate and not its `tests/session/`, #696's primed machine probe among them, with no lane
  run on its branch. BUILD.md section 4.6's lane row, section 4b.3's workflow row and the revision
  log, the workflow's header comment and LINUX.md section 6's row say so. Of the owner's 194 pull
  requests in those weeks 18 changed one of the other packages' paths, and each such pull request
  gets a run of 4 to 8 minutes on each push and one on its merge queue draft, not a required check.
  `wiring` is among them since `wp10/s1-conversation-session`'s `linux_session::conversation` starts
  the real `eileen`, whose Linux parts #457 wired there. `eileen-speech` and `eileen-stub-harness`,
  which that test also starts, are left out: what it runs of them is the same on every OS but for
  `eileen-speech`'s socket, which is `eileen-supervisor`'s `ipc`, and `logic-linux` runs the same
  conversation (`run_stop::e2e`). So is the rest of `eileen-supervisor`, the reaper of
  `wp10/jobs-by-parents-walk` (#801) included, which both conversations check. It advances BUILD.md
  6.12 acceptance 2 and 3 only in that their session evidence now follows the code on a pull
  request; it adds no evidence to either. The choices are WP10's: a `-linux` crate whole and
  `.config/nextest.toml`, over the parts the session tests reach or `tests/session/` alone; and of
  the other packages the parts above, over their three modules whole, none of them, the three crates
  whole, or the two other programs besides. Merged under the owner's word of 2026-12-20 that an
  amendment may merge once its checks pass; not an owner decision, and open to the owner's word.
