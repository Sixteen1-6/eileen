# wp10/jobs-folder

## Progress

- `wp10/jobs-folder` (amendment to WP1's `eileen-core`, WP3's `eileen-harness`, WP2's wiring in
  `eileen-cli` and `eileen-runtime`'s `paths::wide`, the doc line of `harness.unset` in WP0's
  `eileen-trace`, and in Mesh's `mesh/starter.rs` the `Worker` and the parts it asks for, whose
  behaviour stays, on every OS): a general job works in a folder of its own in the user's jobs
  folder, `~/.eileen/jobs/2026-12-23-hello-txt` (BUILD.md 2.15), where the person finds the files.
  Until now it worked in `run/<session>/cwd` of Eileen's data folder.
  - The core names the folder, in the relative path that `SessionSpec.cwd` always was:
    `jobs/<session>/<day>-<slug>` (`work_folder`). The day is the user's local one, by the clock
    and the zone the core is given, when the job is accepted. The slug is the one the job already
    has: lower-case ASCII letters, digits and hyphens, 40 at most before a number, and a plain word
    when the title leaves none. No path with a home in it reaches an effect, the bus or a log.
  - The harness makes it (`component::job_folders`), before it builds the session's grounds and
    files. Making it is the check that it is new, so two jobs that start together, two Eileens, or a
    folder that a person made never share one: a name that is taken gets `-2`, then `-3`. The folder
    alone is among the session's `job_folders`, so other jobs' folders are `Elsewhere`.
  - A job goes on in its folder: a recycled session keeps its spec, and a reroute names the first
    session that worked there, whose folder the harness remembers for the run. A crash of Eileen
    starts no job again (the job is `interrupted`), so nothing has to be remembered past the run.
  - `eileen run` gives the harness `$HOME/.eileen/jobs` (`%USERPROFILE%\.eileen\jobs` on Windows)
    only when neither `--data-dir` nor `EILEEN_DATA_DIR` moves the data folder. A run that one of
    them moves works in `run/<session>/cwd`, as before, so no test writes into the home. So does a
    run whose home is missing, no full path or no text, and a `harness.unset` line says which.
  - The harness gets the jobs folder by its final path, read once at start with the parts that are
    not there yet, as Eileen's data folder is. The registry takes a job's folder as it is written on
    Windows, and a file's class compares final paths, so behind a junction (a profile on another
    drive) or a short name every file of a job in its own folder would be `Elsewhere`. It loses
    the `\\?\` Windows spells a final path with, since `cmd` starts in no such folder.
  - Coding jobs and every other kind, the brain and Mesh's agents keep `run/<session>/cwd`.
  - A folder that cannot be made (a full disk, no permission, a file in the way, a disk that hangs
    past 10 s) ends the session before it starts: the log has the kind of error and no path, the
    core says that the job failed, and Eileen goes on.
  - A worker's `SessionEndpoints::open` runs on the blocking pool, as `wiring/endpoints.rs` asked of
    whoever gives a job a folder of the user's: it reads the final path of a folder outside the data
    folder. A start that is cancelled meanwhile closes what that `open` registers before the core
    hears of its end.
  - It advances BUILD.md 6.12 acceptance 3, slice S1's one Claude job, and closes none: no job by
    the real claude CLI has run on Linux.

## Surprises

- **The folder has to exist before the CLI's driver starts.** The driver makes the scratch folder
  as it writes the session's files, but the endpoints register the job's folders before that, and
  they are not registered again. A number added later would leave the job's own folder `Elsewhere`.
- **A name alone does not say whose folder it is.** The core gives a slug again after seven days,
  past 1,024 newer ones or after a restart, and it never learns the number. So the relative path has
  the first session too, and the harness finds a job's folder by that session, never by its name.
- **The core's own number and the disk's can meet**, as `2026-12-23-hello-txt-2-2`: the second job
  of one name in a run is `hello-txt-2` already, and another run may have left that folder.

## Decisions to record

- The shape of the relative path, remembering a job's folder by session, the 10 s deadline, the 999
  folders of one name, and `run/<session>/cwd` for a home that cannot be used.
- Off Windows, `~/.eileen`, `jobs` in it and each job's folder are made for the user alone (0700),
  as the folders of the sockets and of Mesh's keys are. One that is there already keeps its mode.

These are WP10's choice, merged under the owner's word of 2026-12-20 that an amendment may merge
once its checks pass; not an owner decision, and open to the owner's word.

## Left for later

- The setting `jobs.folder` with its refusals (BUILD.md 2.15). WP7's settings are not loaded yet, so
  a run with a data folder of its own cannot name a jobs folder, and S1's CI scenario (6.4) cannot
  either.
- Mesh's starts that name no folder (the FIXME in `eileen-cli/src/mesh/starter.rs`).
- Saying where the files are: neither Eileen nor the brain is told the folder's final name.
- An empty folder stays when a job's CLI never started, since nothing here deletes in the jobs
  folder.

## Measured, and not yet verified

- One real `eileen run` in the usual data folder of a home made for it, on WSL2 on 2026-12-25, debug
  builds, with a recording for the microphone, a capture file for the speakers, and `run_job`'s
  stand-in for `claude` where the CLI's own installer puts one. The spoken request ended in
  `.eileen/jobs/2026-12-25-hello-file/hello.txt` below that home, which held `hi`. The worker's
  second `Write`, to `../b.txt`, made no file, both folders had the mode 0700, and the log named
  neither the jobs folder nor the home. The speech was the stub's: a run in the usual data folder
  takes no `--stub-speech`, so a script stood where `eileen-speech` is and started it with the
  stub's words.
- The tests of the folder, of a blocked `open` and of a cancel meanwhile passed 40 times of 40 with
  12 busy loops beside them on 12 cores.
- Not yet verified: any of it with the real claude CLI, on a real Ubuntu desktop, on Windows or on
  macOS. No automated test covers a whole run in the usual data folder, since the stubs refuse one:
  the choice of the folder, the harness with it and the core's name are tested each on its own.
