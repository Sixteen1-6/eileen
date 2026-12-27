# What turning the bypass mode off can no longer call back

`amend/mode-off-late`, 2026-12-25: section 2.20 said of agents on other computers that "off holds at
once". The second review of the part between the computers (#1240) showed two ways in which a yes of
the mode still counted after the person had turned it off at home:

- One that had arrived could wait in the node until its agent took it: through a cut link, or a
  night in which that computer slept, with no limit when the mode had no end. Now it counts for five
  seconds there, on a clock that counts sleep.
- One on its way over a slow link arrives late, by a minute and a few seconds at most, since a link
  that confirms nothing for a minute is given up. No clock that both computers share could tell the
  node so. The plan says this now, and home names the calls whose yes was on its way when the person
  turns the mode off, so that nobody takes the word "off" for more than it can hold.

Contract change: none.
