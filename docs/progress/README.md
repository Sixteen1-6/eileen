# Build progress

How far Eileen is along its plan, measured against the plan itself. The owner's progress page
(a private Claude dashboard at <https://claude.ai/artifact/7UDY5Afqb7oMEmJKwDFPPM>) draws its
numbers from the files this folder's script writes.

## What is measured

- **Acceptance items.** Each work package in [BUILD.md](../BUILD.md) section 6 ends in a numbered
  acceptance list, 140 items across WP0 to WP13. An item is `done` when the package's file in
  [docs/wp/](../wp/) records it as passing, with the pull request or CI run that shows it, and
  `partial` when the file records only part of it. A done item counts 1 and a partial one 0.5.
  Merged code that no acceptance item records yet does not count, so a package can have many
  merged pull requests and a low score.
- **Slice S1.** The branches that BUILD.md sections 6.3 to 6.6 and the work package files name on
  slice S1's path, each merged, open (or draft) or not opened, read from the pull requests
  themselves. The audio and speech series pick up their parts (`wp4/s1-audio-*`,
  `wp4/s1-speech-*`) as they open. The last step is the gate itself, WP2's acceptance 1: it reads
  `passed` once `status.json` marks that item done, since a passing run is not a merge.
- **Slice S1 on Linux.** The same steps in the same order, one point each and no half points, so
  the two figures compare. Several of the merged branches run on Windows alone, so each step is
  judged again by what a user on Ubuntu gets from it. Where the branch is neutral code or a plan,
  its merge counts for both. Where it gives Windows a pipe, a tray, a device or an engine, Linux
  needs branches of its own, and the step counts once all of them have merged, the one that wires
  the piece into `eileen run` included where `main` has it wired for Windows. Until then it shows
  the least advanced of them. The last step is WP10's acceptance 3, the slice live on Ubuntu 26.04.
- **Pull requests.** Counts per package, by branch name (`wp4/...`) or title (`WP4: ...`), the
  open ones, those merged in the last 30 days, and merges per week.

## Files

- `status.json`: the judgment of each acceptance item (`s` is `done`, `partial` or `open`, with a
  short `note` and the evidence `ev`), the commit it was judged at (`assessed_sha`), and optional
  short labels. Items it leaves out count as open. The copy here is the baseline judged on
  2026-12-12 at 85b12f6, but for WP10's four items, judged on 2026-12-22 at the commit
  `assessed_wp10` names; the script does not read that field. The scheduled refresh keeps its
  working copy outside the repository and writes nothing here, so this file falls behind the page
  until someone copies the newer one in.
- `build_data.py`: reads `docs/BUILD.md` at `origin/main` of a local clone, every pull request
  through `gh api`, and `status.json`, and writes seven JSON files (`wps`, `items`, `s1`,
  `s1_linux`, `prs`, `weekly` and `summary`), each `{"rows": [...], "meta": [...]}`. Python 3
  standard library only; it needs `git` and a signed-in `gh`. In the clone it runs
  `git fetch origin main` and writes nothing else.

## Running it

```sh
python3 -I docs/progress/build_data.py --repo . --out /path/to/output
```

It prints one line, for example `main 45fc4614; 453 merged, 58 open; acceptance 20.5/140 (14.6%);
slice S1 32/39 steps merged, on Linux 24/39`. A failed `git` or `gh` call stops it with that tool's
message, before it writes anything. Pass `--status <file>` to read judgments from somewhere else.

## Refreshing the page

A scheduled task runs every 4 hours. It looks at what changed under `docs/wp/` and in BUILD.md
since `assessed_sha`, updates the judgments of the items those changes touch, runs the script and
puts the new files on the page. When BUILD.md's acceptance lists or slice S1's branches change,
the script's `PACKAGES` and `S1_FIXED` tables change with them.

## Changing the Linux table

`S1_LINUX` in the script names, for each step's branch, the branches Linux needs (or `SHARED`) and
a short note; `S1_LINUX_AFTER` names the steps whose needs a closing step takes on. The states come
from the pull requests, so a branch that opens or merges under the name the table has needs no
edit for its state. A note on a step with branches of its own tells what Linux lacks; once they have
all merged the script puts a plain line in its place. Edit the table when:

- a planned branch opens under another name, or its work splits: put the real names in its place;
- a step turns out to need more or less on Linux: change its branches and its note together;
- some of a step's branches merge and its note no longer tells what is left: rewrite the note;
- the audio or speech series gains a part. Until the table names it, the part is `not judged` and
  does not count on Linux, and the script says so on stderr. So does the series' last step.
