# Build progress

How far Eileen is along its plan, measured against the plan itself. The owner's progress page
(a private Claude dashboard at <https://claude.ai/artifact/7UDY5Afqb7oMEmJKwDFPPM>) draws its
numbers from the files this folder's script writes.

## What is measured

- **Acceptance items.** Each work package in [BUILD.md](../BUILD.md) section 6 ends in a numbered
  acceptance list, 141 items across WP0 to WP13. An item is `done` when the package's file in
  [docs/wp/](../wp/) records it as passing, with the pull request or CI run that shows it, and
  `partial` when the file records only part of it. A done item counts 1 and a partial one 0.5.
  Merged code that no acceptance item records yet does not count, so a package can have many
  merged pull requests and a low score.
- **Slice S1.** The branches BUILD.md sections 6.3 to 6.6 name on slice S1's path, each merged, in
  review or not opened, read from the pull requests themselves. The audio and speech series pick
  up their parts (`wp4/s1-audio-*`, `wp4/s1-speech-*`) as they open.
- **Pull requests.** Counts per package, by branch name (`wp4/...`) or title (`WP4: ...`), the
  open ones, those merged in the last 30 days, and merges per week.

## Files

- `status.json`: the judgment of each acceptance item (`s` is `done`, `partial` or `open`, with a
  short `note` and the evidence `ev`), the commit it was judged at (`assessed_sha`), and optional
  short labels. Items it leaves out count as open. The copy here is the baseline judged on
  2026-12-12 at 85b12f6. The scheduled refresh keeps its working copy outside the repository and
  writes nothing here, so this file falls behind the page until someone copies the newer one in.
- `build_data.py`: reads `docs/BUILD.md` at `origin/main` of a local clone, every pull request
  through `gh api`, and `status.json`, and writes six JSON files (`wps`, `items`, `s1`, `prs`,
  `weekly` and `summary`), each `{"rows": [...], "meta": [...]}`. Python 3 standard library only;
  it needs `git` and a signed-in `gh` and changes nothing in the repository.

## Running it

```sh
python3 -I docs/progress/build_data.py --repo . --out /path/to/output
```

It prints one line, for example `main 85b12f6; 170 merged, 33 open; acceptance 20.0/141 (14.2%);
slice S1 12/28 steps merged`. Pass `--status <file>` to read judgments from somewhere else.

## Refreshing the page

A scheduled task runs every 4 hours. It looks at what changed under `docs/wp/` and in BUILD.md
since `assessed_sha`, updates the judgments of the items those changes touch, runs the script and
puts the new files on the page. When BUILD.md's acceptance lists or slice S1's branches change,
the script's `PACKAGES` and `S1_FIXED` tables change with them.
