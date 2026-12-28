# How an app is opened for the user on a Mac

`claude/project-thread-lls9br`, 2026-12-27, from WP5's first part, which builds `user_launch` for
macOS ahead of WP0's phase B (section 6.7).

- **`/usr/bin/open` starts with no variables** (section 2.1). It was to have the user's own and no
  others. Launch Services gives an app what the program that asks for it has, on top of what
  `launchd` gives every app of the user's, and nobody can take one of these away again. "The user's
  own" would have to be sorted out of Eileen's, where a key or a setting of hers can stand, and what
  is overlooked goes to every app that she opens. With nothing to pass on there is nothing to
  overlook: on macOS 15, 26 and 27 an app that is asked for from an empty environment has exactly
  the variables of one that `launchd` opens by itself
  ([a run on GitHub's Macs](https://github.com/Sixteen1-6/eileen/actions/runs/52149685929)). cua's
  driver, which found the same about Launch Services, puts such an environment together from the
  user's account for
  [each app it opens](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/apps/launch_env.rs#L1-L30).
- **Only a bundle is opened.** `open -a` with the path of a script runs it, seen on the same Macs.
  So `user_launch` refuses whatever is not the full path of a folder that is called an app.
- **`Apps::launch` answers 0 for an app of which no process is found by then** (section 3.4), as when
  it has handed over to another app and ended. An app of several names is in `Apps::index` once for
  each, so that the user can say any of them. The docs of the trait say so.
- **Nothing opens over a question for the user's finger or password** (section 3.4). The server sees
  such a question in the list of windows, which takes the permission for Accessibility on a Mac, and
  an app opens without that permission too. So `Apps::launch` looks for one itself.

Contract change: none. No decision changes.
