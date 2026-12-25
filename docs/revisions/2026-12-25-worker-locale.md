# A worker's shell splits a line as Eileen does

`amend/worker-locale`, 2026-12-25. Eileen judges a worker's shell command as UTF-8. In a locale
whose characters have two bytes, such as `zh_CN.eucCN`, bash takes the last byte of a letter such as
`中` and the quote after it for one character, so that what stood in quotes runs as a command.
Section 2.12 now gives a worker `LC_ALL`, `LC_CTYPE` and `LANG` in UTF-8: the language that they
name stays, their character set does not, and neither do `C` and `POSIX` change.
Contract change: none.
