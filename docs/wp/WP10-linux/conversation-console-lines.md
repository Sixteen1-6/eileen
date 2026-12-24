# wp10/conversation-console-lines

## Progress

- `wp10/conversation-console-lines` (fix, test support only): the tests that hold slice S1's stub
  conversation with the real `eileen` (`eileen-shell-linux::it::run_stop::e2e` and the desktop
  lane's `linux_session::conversation`) find its answers among whatever else `--console` prints.
  `tests/common/conversation.rs` took the console's first four lines for the four answers, so three
  of the tests failed on the owner's #900, whose console first says that Eileen is starting. Now a
  line that is neither what was heard nor what Eileen says passes, wherever it comes; one of those
  that is not the next answer fails at once; and every line read is in the failure's message, as
  before. A run refused the owner's pipe, which `linux_session::conversation` skips on outside the
  lane, prints nothing on the console today, on `main` or with #900, because it takes the pipe
  before the console starts. The check also accepts lines before the refusal, in case that order
  changes.
  `run_stop::console_lines` holds all of it with no program. It advances none of BUILD.md 6.12's
  acceptance items; it keeps the tests behind acceptance 3's stub conversation passing on `main`
  and with #900's lines.

## Decisions to record

- The four answers share one bound, `HANG` (40 s), where each had its own. A console that keeps
  printing would otherwise let a missing answer wait for as long as it prints. The recording lasts
  11 s, and the whole test 13 s on this WSL2 machine, 23 s in a full `cargo xtask ci` there beside
  other builds.
- What counts as talk is a line that starts with `heard` or `says`, as `eileen-cli`'s `run::e2e`
  has it in #900. That console's `shows`, for an answer put on the screen instead of spoken, passes
  as any other line does: the spoken answer is then missing, which fails.
