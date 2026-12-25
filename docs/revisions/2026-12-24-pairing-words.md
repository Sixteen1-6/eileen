# Pairing compares one value of both keys

`amend/pairing-words`, 2026-12-24, for sections 3.3.9, 4.7 and 6.13 and decision D96. The plan had
each computer show the other's fingerprint. Somebody who saw the code can sit between the two
computers and pair with each of them under one key. Then both screens show the same fingerprint,
which looks right. Both computers now show one value made from both of their keys, which is the same
on both only if they met each other, as [KDE Connect][kde] does.

The table of fuzz targets has a row for `mesh_agents`, which is built.

Section 3.3.9 said that a `mesh_start` or `mesh_tell` whose answer did not reach the caller can
always be made again without doing anything twice. That holds when the other computer gave no answer
in time, and while the first call is still under way. It does not hold for an answer that was given
and that nobody heard, since `eileen-mcp` cannot tell a tool that its caller gave up. The section
and the contract now say which.

[kde]: https://github.com/KDE/kdeconnect-kde/blob/45e8557/core/backends/pairinghandler.cpp

Contract change: only the words of `eileen-contracts::tools::mesh`.
