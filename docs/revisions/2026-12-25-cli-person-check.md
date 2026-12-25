# The binary asks the system about the person

`amend/cli-person-check`, 2026-12-25. Section 3.1 gives `eileen-cli` two more crates that it may
depend on. Section 2.5 has the system's own check of the person (`eileen_platform::PersonCheck`,
decision D108) opened by whatever program shows the request, and one of them open at a time on a
computer, by the lock file `person-check.lock`. `eileen mesh serve` is the first to show one, in its
terminal. So the binary names the trait, picks the platform's check, and finds the lock where every
machine-wide file lies, which `eileen_buildguard::samples::machine_root` alone knows (section 2.15).
The row also names `audio-mac` now, which the binary already uses on macOS.
Contract change: none.
