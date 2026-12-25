# The system's own check of the person can answer an approval

`amend/system-yes`, 2026-12-24, for WP12's stage S2. An agent on another computer asks the person at
this one, where there may be no HUD, hotkey or voice yet, and the owner said the yes is Touch ID.
Section 2.5 now names the system's own check of the person (Touch ID or the Mac's password, Windows
Hello, polkit) as one more form of the user's input, with its rules: one check answers one question,
the process that holds the question asks for it, the whole request stands in Eileen's own window
beside it, and it closes after two minutes at most. Section 2.6 sends no input while it is open.
Section 6.13 makes it the only answer to a request from another computer. Sections 3.3.4 and 3.4
gain `ApprovalSource::PersonCheck` and the trait `PersonCheck`, and invariant 7 of section 4.7 and
acceptance 5 of section 6.3 hold one check to one question. Decision D108.
Contract change: `bus`.
