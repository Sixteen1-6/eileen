# wp10/path-places-linux

## Progress

- `wp10/path-places-linux`, #855 (amendment to WP2's `eileen-runtime` and `eileen-cli` and BUILD.md
  section 2.12, on the classes of `wp10/path-classes-linux`, #822): the runtime's placement takes a
  `PathForm`, the second part of the proposed record "The runtime's path classes on Linux"
  ([WP10-linux.md](../WP10-linux.md), Decisions to record, whose Status says which choices it builds
  and where it goes past them). `place`'s `Grounds` carry the form, and in Linux's `qualify` keeps an
  absolute path and joins any other with `/`, the allow-list is the form's, `//host/share` is no
  share, a variable's name keeps its case with `~` as `HOME` alone, a `HEAD` that is a link counts
  as git counts it, a desktop entry's target is placed as a `.lnk` file's is on Windows, and a path
  that starts or ends with a blank is `Unknown`, since the claude CLI trims it before it opens it.
  `RunWide` reads Linux's layout (`paths/wide/linux.rs`: `HOME`, the XDG base folders, nono's Linux
  groups, and the snaps and Flatpaks of the browsers it lists) through the servers' probe, and
  `eileen-cli` registers a Linux session with its environment as spelled and its own folders as
  final paths (`RunWide::place_job`), but for one the probe cannot read, one in Eileen's data folder
  and one that would turn the home or Eileen's data into the job's. The end that matters, a worker's
  `Write` into its own folder reaching the core as one it passes and a file call anywhere else
  refused, holds from the hook the CLI posts to the real core's answer, over real files with
  `LinuxPathProbe` (`eileen-shell-linux::it::path_places`), and over the fake on every OS
  (`eileen-runtime`'s `paths::place::tests::linux` and `loopback::server::tests`). Windows' verdicts
  are unchanged, and Windows still registers a session's folders as written. What it leaves open is
  under Still open in WP10-linux.md. It advances BUILD.md 6.12 acceptance 3, and closes none: no job
  by the real claude CLI has run on Linux. The choices are WP10's, merged under the owner's word of
  2026-12-20 that an amendment may merge once its checks pass; not an owner decision, and open to
  the owner's word.

## Findings for other packages

- **A blank before a path hides it from `place` in Windows' form** (WP2). The claude CLI trims a
  path before it expands `~/` or tests for an absolute one (read in the published code of 2.1.80
  and 2.1.112), and its Grep posts the hook the path untrimmed. In Windows' form `place` joins such
  a text to the working folder, so over the table tests' fake `\t~/.ssh/id`, a tab before
  `C:\Users\u\.ssh\id`, a space before `C:/Users/u/.ssh/id` and a tab before `\\nas\x\a` are each
  one `JobFolder` name, which the core passes, while the tool opens the other file. Linux's form
  refuses a text that starts or ends with a character JavaScript's `trim` removes, U+FEFF among
  them (`trimmed` in `crates/eileen-runtime/src/paths/place.rs`). Asked of WP2: the same rule in
  Windows' form, left as it is here since Windows' verdicts were not to change. Not checked with
  `WinPathProbe` over real files, nor against the CLI versions Eileen accepts (2.1.284 or later),
  whose code is not published as text.
