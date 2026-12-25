# wp10/run-job-linux

## Progress

- `wp10/run-job-linux` (feature, tests only): slice S1's Claude job runs through the real
  `eileen run` on Linux, `eileen-shell-linux::it::run_job::e2e`, one test. The speech process hears
  "Eileen, create a file called hello dot txt containing hi.", the brain's session calls
  `jobs_dispatch` through `eileen-shim`, a worker's session starts, its `Write` of `hello.txt`
  passes the `PreToolUse` hook that Eileen's settings file names, the file holds `hi` in
  `run/<session>/cwd` of the data folder, and Eileen says "Hello file is done. Claude says: Created
  hello.txt containing hi.", whose sound is in the capture. The worker's second `Write`, of
  `../b.txt`, is refused and makes no file. The job is accepted, started and completed once each on
  the console, its processes are gone while Eileen still runs, and SIGINT leaves no process, no pipe
  file and nothing on stderr. The claude CLI alone is played: `eileen-stub-harness` writes what the
  models say, and this test binary, run again in the session's own process, uses the tools as the
  CLI does. `tests/common/conversation.rs` links `eileen-shim` beside the other programs and lets a
  test choose what is heard. It settles the Linux half of point 43 of
  [WP10-linux.md](../WP10-linux.md)'s Findings for other packages, advances BUILD.md 6.12 acceptance
  3, one Claude job, and closes none: no job by the real claude CLI has run on Linux.

## Surprises

- The scripted `claude` can wait for a user's line and for a length of time, and not for a tool. A
  script that went on by itself after its `tool_use` would end its turn whether or not the tool was
  used. So the stand-in writes the tool's result to the stub too, where an `await_user` line waits
  for it. The turn stays open until the tool has answered, and no `delay` line is in either script.
- Every process of a run is given the same script (`--stub-harness` sets `EILEEN_STUB_SCRIPT` for
  all), the brain's, the workers' and the model probe's. The stub takes `--stub-script` before that
  variable, so the stand-in names the brain's or the worker's by the role in the session's MCP file.
- A child's stderr reaches Eileen's log only as a length and a hash. The stand-in's stderr goes to a
  file beside the programs, which the test prints when the announcement never comes and expects to
  be empty at the end.

## Decisions to record

- The tools are used by the test binary and not by `eileen-stub-harness`, which stays as it is while
  #1223 changes it. If the stub learns to start the servers that its `--mcp-config` names, as point
  43 asks of WP3, and to post hooks, this stand-in can go, and the same test can run on Windows.
- `eileen-shell-linux` has `serde_json` as a dev-dependency, since the stand-in reads the settings
  and MCP files, the stream and the answers that the CLI reads.

Both are WP10's choice, merged under the owner's word of 2026-12-20 that an amendment may merge once
its checks pass; not an owner decision, and open to the owner's word.

## Measured, and not yet verified

- On this WSL2 machine (Ubuntu 24.04, 12 cores), debug builds, on 2026-12-25: the test passed 14
  times of 14. The six on an otherwise idle machine took 10.1 to 10.2 s each, and the eight with 12
  busy loops beside them 12.9 to 14.0 s. The recording's 3 s of quiet, the core's second of quiet
  before it announces, and the sound of the two lines are most of it.
- Seen failing with each of these broken, and passing again after: the hook not posted for `Write`,
  a `Write` made only after a refusal, the shim not called, a process left by the worker, a core
  that passes any path, a core that passes `Write` for no job, and an announcement without sound.
- Not yet verified: any of it with the real claude CLI, whose hook, use of a tool and result the
  test only plays; the folder `~/.eileen/jobs` (BUILD.md 2.15), which no job
  gets yet; and a worker's narration, which the core drops until WP1 builds it.
