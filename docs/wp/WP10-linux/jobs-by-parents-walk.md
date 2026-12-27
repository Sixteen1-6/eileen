# wp10/jobs-by-parents-walk

## Progress

- `wp10/jobs-by-parents-walk`, #801 (amendment, with `wp10/run-adopts-orphans`, #818, below; the
  proposed record "On Linux, a caller's job is the one its proven parents reach, with the core as
  subreaper"): that record's choice 1 (i), and choice 2's call without its place in the run.
  `Peer::facts` walks up the caller's parents in `/proc` (`eileen-supervisor`'s
  `ipc::linux::lineage`, in the shape of #734's walk for macOS) in place of comparing sessions, so a
  Bash command, which the claude CLI starts in a session of its own (point 44 of
  [WP10-linux.md](../WP10-linux.md)'s findings), is in its worker's job. A link is proven when, with
  the parent's `/proc/<pid>` folder open, the child's `stat` still names that parent, and the parent
  started no later. The walk ends in a job, at a registered leader still unreaped; outside, at a
  process older than the core, at PID 1 or at one with no parent in the PID namespace; and unknown,
  an error that every caller check refuses, at the core, at an unproven link or past 256 processes.
  A caller in a PID namespace below the core's is never outside, only in a job or unknown: the
  kernel gives an orphan there to that namespace's own PID 1 and not to the core, so a member that
  entered a container of the user's with `nsenter` could orphan a process to a parent outside (seen
  on this machine with `unshare -Urpf` and a scratch test, not committed, since Ubuntu's runners
  restrict user namespaces; without the check `Peer::facts` said outside, with it unknown). The cost
  is that a caller inside such a container is refused. A parent may be another user's (`sudo`,
  `sshd`); only the caller itself is held to `Peer::open`'s checks. `ipc::adopt_orphans` makes a
  process the child subreaper of what it starts, and where it was not called nothing but the process
  itself is shown to be outside. `run_callers`' rows (c) and (d) flip to MACOS.md section 6's
  answers, with the test's run making that call
  (`eileen-shell-linux::it::run_callers::each_server_takes_a_caller_by_its_place_in_jobs_by_proven_parents`).
  Four tests have new names: `run_callers`' (`..._as_linux_jobs_by_session_do`), `run_admission`'s
  `the_same_hook_from_a_child_in_no_registry_is_refused` (`..._from_outside_every_job_is_refused`),
  and the supervisor's `a_descendant_that_leaves_its_session_is_still_in_its_job`
  (`a_grandchild_is_in_its_job_until_it_leaves_the_session`) and
  `what_a_reaped_child_left_behind_is_unknown` (`a_session_whose_leader_is_reaped_matches_no_job`).
  Eleven tests of the walk over tables (`eileen-supervisor::ipc::linux::lineage::tests`) and seven
  against real processes (`eileen-supervisor::tests::jobs::linux`), with the start check and the
  second read of the link each taken out in turn and seen to fail one. A `stat` line of a process
  reaped as it is read names parent 0 and session -1 (`do_task_stat`, `fs/proc/array.c` at v6.18),
  which the parser refuses, so it is never taken for a process with no parent. It changes LINUX.md
  section 5's `Jobs` bullets, points 6, 41 and 44, the Still open bullet on `ipc` and the cgroup
  scope's Planned one, all in WP10-linux.md; Measured, below, has the walk's cost. It advances
  BUILD.md 6.12 acceptance 3, one Claude job, by itself in tests only: `eileen run`'s call of
  `adopt_orphans`, without which every caller from outside the run's jobs is refused, and the reaper
  of what the core adopts are `wp10/run-adopts-orphans`'s (below), which merged into this branch
  first, so `main` takes both as this pull request's one commit. The choices of both are WP10's: the
  record's choices 1, 2 and 3 as it recommends them, merged under the owner's word of 2026-12-20
  that an amendment may merge once its checks pass; not an owner decision, and open to the owner's
  word.
- `wp10/run-adopts-orphans`, #818 (into `wp10/jobs-by-parents-walk`, on `main` with #801; amendment
  of WP0's `eileen-supervisor` and one call in WP2's `eileen-runtime`): `eileen run` adopts what its
  jobs orphan and reaps it, choices 2 and 3 of the same record. `cli/run.rs` calls
  `ipc::adopt_orphans` once, before the wiring, and a run that cannot adopt does not start. The call
  now also starts a task, `supervisor.orphans` (`eileen-supervisor`'s `linux::orphans`), which at
  each `SIGCHLD`, and after 5 s without one, lists the core's children on the blocking pool and
  reaps each adopted one that has exited, by pidfd, at most one sweep every 20 ms. It never takes a
  child another part waits for. tokio waits for each of its own by its number, a dropped one's from
  a queue it reads at `SIGCHLD`, and the guard's thread for the guard's (`supervisor.reap`), so
  nothing in the core waits for any child at large. The supervisor holds each child it forks in a
  set (`Supervised`), locked from before the fork until the child is in, and lets go of it once it
  is reaped; the guard is told by its session, the core's own. `run_callers`' run is now `eileen
  run`'s own function (`eileen_runtime::cli::run`) around the test's servers, in place of one of the
  test's own that made the call itself. So row (e), the owner's hello welcomed from outside, rests
  on the product's call: without it the row read `closed closed 403`. A new row (g), a command's
  process left by a double fork and `setsid`, is refused by all three servers and then reaped
  (`eileen-shell-linux::it::run_callers::each_server_takes_a_caller_by_its_place_in_jobs_by_proven_parents`).
  The real `eileen` keeps the owner's token to itself (`cli/run/servers.rs`), so no process can be
  welcome on its owner's pipe yet. `run_stop::e2e` and `linux_session::conversation` hold it instead
  to the reason its log gives for refusing the test's `Stop` hook, a caller not inside the job and
  not one whose job cannot be shown, and to having reaped the process each start of its stub leaves
  behind. The stub runs there under a second name, since the process its script leaves is a child of
  the run's with the script's name until it has become `setsid`, and `wp10/run-shell-mutes`' tray
  test, which looks for the brain as it starts, could take it for one. Eleven tests of the reaper
  (`eileen-supervisor::tests::linux::orphans`), one of which runs 60 rounds, each of 4 children that
  leave an orphan and whose status is awaited, 4 that are dropped and 4 whose program is not there.
  It changes LINUX.md section 5's Supervision and `Jobs` bullets, the Still open bullet on `ipc` and
  the Planned one on that record. It advances BUILD.md 6.12 acceptance 3, one Claude job: the run's
  servers tell a worker's command from the user's own in the product, the real CLI aside. What the
  core adopts and still runs when the run stops is not ended (choice 4).

## Measured, and not yet verified

- For `wp10/jobs-by-parents-walk`, on this WSL2 machine on 2026-12-22, at load averages of 1.0 to
  1.6: how long `Peer::facts` takes for a caller some links below its job's leader, the whole call,
  with the caller's image (a median of 7 to 10 us of it), in a test build (no optimisation). The
  processes are `eileen-supervisor`'s test binary run again, one under the other, each below the
  leader in a session of its own; three runs of 1000 calls at each depth, with the range of the
  three medians:

  | The caller | Least | Median | Most |
  |---|---|---|---|
  | outside, older than the core | 41 us | 41 to 42 us | 0.25 ms |
  | the leader itself, as for a hook | 42 us | 43 us | 0.16 ms |
  | 1 link below it, as a shim | 74 us | 75 to 76 us | 0.27 ms |
  | 2 links, as a Bash tool's command | 0.11 ms | 0.11 ms | 0.31 ms |
  | 8 links | 0.30 ms | 0.30 to 0.31 ms | 0.52 ms |
  | 32 links | 1.1 ms | 1.1 ms | 3.2 ms |
  | 255 links, the longest chain it follows | 8.4 ms | 8.5 to 8.6 ms | 13.5 ms |
  | 256 links, refused at the bound | 8.4 ms | 8.5 to 8.6 ms | 13.3 ms |

  So a link costs about 33 us, and the bound under 14 ms, within the loopback server's `read_within`
  and the dispatcher's 5 s. These ran before the check of the caller's PID namespace, which only a
  walk that leaves the run makes: one run of 1000 calls each way, with `Peer::open` in the time, had
  a median of 67 us with it and 61 us without. Not yet verified: a release build, a machine under
  more load, and the real claude CLI's shim and Bash commands as callers.
- For `wp10/run-adopts-orphans`, on the same machine on 2026-12-22, at load averages of 9 to 10: how
  long one sweep of the reaper takes, the whole of `sweep`, on the thread of the blocking pool it
  holds, in a test build (no optimisation), with a scratch test, not committed. The supervised
  children were `/bin/sleep`, each orphan a shell that had exited; three runs of 200 sweeps, 20 with
  20 orphans, with the range of the three medians:

  | Supervised children | Orphans it reaps | Median | Most |
  |---|---|---|---|
  | 2, as a run with its speech process and its brain | none | 0.08 to 0.17 ms | 4.6 ms |
  | 2 | 1 | 0.15 to 0.24 ms | 0.76 ms |
  | 20 | none | 0.43 to 0.78 ms | 7.3 ms |
  | 100 | none | 2.0 to 3.4 ms | 10.1 ms |
  | 100 | 20 | 2.7 to 4.2 ms | 4.8 ms |

  So with sweeps at least 20 ms apart the reaper takes about 1% of one core with a run's children
  even while they exit without end and leave an orphan each time. Not yet verified: a release build,
  and a run with the real claude CLI.
