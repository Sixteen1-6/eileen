# wp10/path-classes-linux

## Progress

- `wp10/path-classes-linux`, #822 (amendment to WP2's `eileen-runtime` and BUILD.md section 2.12, on
  the `PathForm` of `wp10/path-rules-linux`, #516): the runtime's class rule takes a `PathForm`, the
  first part of the proposed record "The runtime's path classes on Linux"
  ([WP10-linux.md](../WP10-linux.md), Decisions to record, whose Status says which choices it builds
  and where it goes past them). In Linux's form `/` is the one root and the one separator; the job's
  folders, git directories, snapshot and toolchains match by exact names, and tier 3 in any case, as
  before; a path that names a process's folder of `/proc`, as written or final, is `Credential`
  whatever the scope, and any other path off the allow-list, or with a NUL or U+FFFD in it,
  `Unknown`; so is a path that an 8.3 short name (`SSH~1`, which a Windows drive's mount opens)
  could put in a stricter folder; and `PathScope::data_dirs` lists Eileen's data folders, none being
  as strict as a broken one. Windows' form gives the verdicts it gave: its tables' rows are
  unchanged. The Linux rows run on every OS (`eileen-runtime::paths::tests::linux`), with one for
  each way a path can look like the job's own; the same ways over real links, folders and recorded
  mounts, read by `LinuxPathProbe`, are `eileen-shell-linux::it::path_classes`; and the
  `windows_path` fuzz target checks Linux's invariants too, with thirteen seeds. What the tests
  leave open is under Still open in WP10-linux.md. It advances BUILD.md 6.12 acceptance 3 by the
  classes slice S1's Claude job needs, and closes none: `place` and `RunWide` read Windows'
  form until the next part (`wp10/path-places-linux`, #855), so a Linux path stayed `Unknown` in a
  run until then. The choices are WP10's, merged under the owner's word of 2026-12-20 that an
  amendment may merge once its checks pass; not an owner decision, and open to the owner's word.
