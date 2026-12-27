# wp10/lane-tumbler

## Progress

- `wp10/lane-tumbler`, #549 (amendment of BUILD.md section 4.6 and the desktop lane's workflow and
  script): the Linux desktop lane installs tumbler, XFCE's thumbnail service
  (`org.freedesktop.thumbnails.Thumbnailer1`), which the session bus starts from its service file's
  `Exec` line, as `dbus-run-session`'s bus has no systemd activation. Before the tests, `session.sh`
  has it make the `normal` thumbnail of a copy of weston's background in the session's own folder,
  failing the step when none comes within 20 s, and then removes both; the run's summary records the
  process that serves the name and whether its cgroup is the session's, the thumbnail's size,
  `Thumb::URI` and `Thumb::MTime`, and whether the service still runs after the tests. Its
  `Linux desktop` run 50358372893 at 08fc854 measured it: tumbler 4.20.1-1 installed with the rest
  of the list in 67 s on a cache miss, and in both session steps a tumblerd the bus started from the
  `Exec` line, in the session's own scope, made a 128 by 96 thumbnail with both keys; 95 of 95
  `linux_session` tests passed. That run predates `wp10/session-thumbnailer` (#545), since which the
  `RecentSources` stage asks tumbler for thumbnails. The four cases that need one failed in run
  50410927007, before #563 added support for tumbler's microsecond timestamps, and pass since: in
  run 51065716622 at 0875c234, with 105 of 105 `linux_session` tests, on a stage that takes nothing
  but a kept thumbnail from them where the bus names a thumbnailer. It advances BUILD.md 6.12
  acceptance 2 toward `RecentSources`' real-service half, giving the lane its first program that
  writes the freedesktop thumbnail cache, and narrows the Still open bullet on the `Apps` and
  `RecentSources` suites. The choices are WP10's: tumbler on a lane that stands for GNOME, over no
  thumbnail service there, and a step that fails at its start when no thumbnail comes, over a check
  of the name alone or none. Merged under the owner's word of 2026-12-20 that an amendment may merge
  once its checks pass; not an owner decision, and open to the owner's word.
