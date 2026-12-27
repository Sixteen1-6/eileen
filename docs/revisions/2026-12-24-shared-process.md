# One start and one end for a process that runs agents

`amend/shared-process`, 2026-12-24, for WP12's stage S2. A Mesh node starts agents as `eileen run`
does, so it needs the same start and end around its work: the logs, the runtime, the session id,
the stop signals, and `adopt_orphans()` and `end_run()` in their places. They move out of
`eileen_runtime::cli::run` into `eileen_runtime::cli::Process`, which both use, and
`cli::data_dir()` says where the data folder is. `eileen run` behaves as before. Section 3.1 names
`Process`, and sections 4.6 and 4b.3 count its file among those whose changes start the Linux
desktop lane.
