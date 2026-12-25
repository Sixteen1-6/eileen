# The Mac's check of the person is built, and a question can ask for the finger alone

`amend/mac-person-check`, 2026-12-24, for WP12's stage S2 and WP13. `eileen-shell-mac` implements
section 3.4's `PersonCheck` through LocalAuthentication, so section 4.1 names that framework beside
the audio crate's, and section 3.1's `lint-repo` rule lets this one crate link it. In section 3.4
`PersonCheck::question` also takes a `CheckBy`: `Finger` for the questions that no password may
answer, since an agent may have been given the account's. It falls back to the usual question only
where the computer has no sensor or no finger is enrolled. It is refused while the sensor is locked
or its keyboard is disconnected, which can both be brought about on purpose, and under a closed lid,
where the Mac does not tell such a keyboard from none. Section 2.20, whose two questions these are,
says so too. [MACOS.md](../MACOS.md) section 4 says how the Mac asks, and section 9 what the first
window has to show. Decision D108.
Contract change: none.
