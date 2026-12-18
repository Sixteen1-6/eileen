# Actual headless Eclipse SUMO traffic simulation

`simulate` builds an original intersection with `netconvert`, identifies the east/west phase from generated connection link indices, runs `sumo`, and parses floating-car and trip records. Delay statistics identify their completed-trip denominator and report unfinished trips. The package uses separately installed SUMO tools.

## Verification scope

All animation positions come from SUMO vehicle traces. The local experiment is not a calibrated real-city forecast. The package includes the relevant upstream SimSkill procedures for building intersections and analyzing outputs.

The browser acceptance suite lives in `store/viewers/studio-viewer/test/studios.e2e.mjs`.
`TESTING.md` beside that viewer records commands, outcomes, screenshots and coverage.
Upstream source revisions are in `upstream.lock.json`. No user application configuration is written by setup.
