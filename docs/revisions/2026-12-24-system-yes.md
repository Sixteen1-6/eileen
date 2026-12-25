# The system's own check of the person can answer an approval

`amend/system-yes`, 2026-12-24, for WP12's stage S2. An agent on another computer asks the person at
this one, where there may be no HUD, hotkey or voice yet, and the owner said the yes is Touch ID.
Section 2.5 now names the system's own check of the person (Touch ID or the Mac's password, Windows
Hello, polkit) as one more form of the user's input, with its rules: the person opens it, one check
answers one question, the process that holds the question asks for it, the whole request stands in
Eileen's own window beside it, and it closes after two minutes at most. Section 2.6 sends no input
while it is open, which `person-check.lock` of section 2.15 tells the desktop server. Section 2.12
lets it change a Safety setting and allow a command that Eileen cannot read, as a click does.
Section 6.13 makes it the only answer to a request from another computer. Sections 3.3.4 and 3.4
gain `ApprovalSource::PersonCheck` and the trait `PersonCheck`, invariant 7 of section 4.7 and
acceptance 5 of section 6.3 hold one check to one question, and section 7 names what a program that
runs as the user could still do. Decision D108.
Contract change: `bus`.
