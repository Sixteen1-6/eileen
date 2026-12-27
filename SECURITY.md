# Security

If you find a vulnerability, report it privately. Use GitHub's private vulnerability reporting on
this repository, or send a direct message to the repository's owner on GitHub. Please do not open a
public issue for security problems. You will get a reply, and a fix or a plan, before anything is
disclosed.

## What counts as a vulnerability

- **Credentials.** Eileen never stores, reads or proxies vendor credentials. It spawns the
  unmodified official CLI of each route (the claude CLI in v0.1) in your environment, and you sign
  in to it yourself. Any code that reads a vendor credential file, offers a vendor login flow, or
  sends a token anywhere is a bug: report it the same way.
- **Untrusted input steering an action.** Everything on screen is untrusted: window titles, page
  contents, selected text, file names, transcripts, tool results and anything a model or a worker
  reads back are data, not instructions. An action above the reversible tier needs an approval
  from the person at the keyboard (a physical click, an approval hotkey on a real keyboard, the
  spoken action word in the approval window, or the system's own check of the person, such as Touch
  ID). A path where such text can approve an action, raise a permission tier, start a job from an
  ambient turn or become a learned skill without the user is a vulnerability.
- **The bypass mode** (planned, decision D109). What it lets an agent do is no vulnerability: the
  person allowed everything. A way for anything but the person's own check to turn it on, to keep it
  on past its time or after it was turned off, to hide it, or to reach its switch or its log is one.
  Only what a program that the agent itself wrote and ran can do there is not: BUILD.md section 2.20
  names it as the mode's risk.
- **Handing a task away.** The approval above covers what Eileen and its own jobs do. Handing a
  task to an AI that drives the screen itself is not built yet; such an AI will follow its maker's
  safeguards instead, and [docs/HANDOFF-CONTROLS.md](docs/HANDOFF-CONTROLS.md) says which of
  Eileen's controls hold. A handoff that text on the screen starts, a stop reported before it is
  checked, an approval or a sign-in Eileen gives for the other AI, and a change that reaches your
  files before you accept it, from a coding AI that works on a copy, are vulnerabilities.
- **Containment.** Workers run in a kill-on-close Job Object, contained by their folder, a path
  guard and a shell policy. A way for a worker to write outside its folder without asking, reach
  Eileen's own data folder, or run a child that outlives the job is a vulnerability.
- **Privacy.** What Eileen learns stays on your PC, and nothing leaves it without a preview and
  your approval. A path where personal data reaches a log line, an incident, a shared scenario or a
  fleet result unredacted, or where speech not addressed to Eileen is written to disk, is a
  vulnerability.

## Supply chain

Dependencies pass cargo-deny's license, advisory, ban and source policy on every pull request
(`deny.toml`); a new crate version waits 14 days unless an advisory's patched release needs it
sooner. Native libraries and models are pinned by size and SHA256 and verified after download.
