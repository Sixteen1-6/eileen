# What the tool list's 15 KB target measures

`amend/tool-list-target`, 2026-12-25, for #257. Section 2.6 said "The worker-visible list stays
under about 15 KB" without saying what is measured. It now says: each toolset's `tools/list`
entries as the shim serves them, in compact JSON, with the contract schema less `$schema`,
`title`, its top-level description and its `x-eileen-*` keys, which only Eileen reads.
`eileen-mcp` holds each toolset under a ceiling a little above its measured size, and a toolset
over 15 KB (brain, act, desktop and apps today) carries `FIXME(#257)` until its descriptions are
shortened, the desktop ones with WP5's tool specs. Bytes, not tokens, since tokens differ by
vendor and nothing measures them. Which toolsets a worker gets (section 3.3.9) does not change.
