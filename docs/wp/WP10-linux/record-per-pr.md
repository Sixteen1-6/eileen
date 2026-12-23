# wp10/record-per-pr

## Progress

- `wp10/record-per-pr` (docs): each later pull request of WP10 records itself in a file of its own
  in `docs/wp/WP10-linux/`, of which this is the first, and the lists of
  [WP10-linux.md](../WP10-linux.md) that they all added to are closed. On 2026-12-23, 129 of WP10's
  199 merged pull requests had edited that one file, and each of its 10 open ones into `main`
  conflicted with `main` in it. It changes no code and advances none of BUILD.md 6.12's acceptance
  items.

## Decisions to record

- One small file for each change, in place of one file that everyone edits, is
  [towncrier](https://github.com/twisted/towncrier/blob/45614dc351dbb3a0eaeddd7a9fcf614f0c9988a3/README.rst)'s
  answer to the same conflicts, taken here. Towncrier folds its files into one at a release;
  nothing folds these, so a citation of one stays good.
