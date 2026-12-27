# Eileen's pipes exist on Linux

`amend/linux-pipes`, 2026-12-24. Sections 2.12, 3.1 and 3.3.8 still said that every call of the
supervisor's `ipc` module answers `Unsupported` on Linux until WP10 builds the socket forms. WP10
built the sockets in #456 and the caller checks in #463, and `docs/LINUX.md` section 5 describes
them. The three sentences now say so, and name what that section still plans. Nothing else changes.
