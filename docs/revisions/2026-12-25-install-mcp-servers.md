# How an approved MCP server gets onto the computer

`claude/project-thread-glax4u`, 2026-12-25, from WP6. Sections 2.5 and 6.8 had one command of npm's
or uv's install a server. Either picks the server's packages itself while it installs. npm can
leave one out without an error, and npm 10 can run a package's own code even with
`--ignore-scripts`. The steps of an install are built now (#963, #1019, #1219, #1254, #1284 and
#1302), after reading how other installers do it and playing them with real packages. What runs them
is still to come. [WP6-apps.md](../wp/WP6-apps.md) has the sources, the trials and the reasons. The
plan now says how they go:

- Section 2.5, the lookup: it reads the registry's reply page by page and keeps only the servers
  that name the app. The registry finds a term anywhere in a name and sorts by name, so of the six
  servers for DaVinci Resolve only two were among its first 30 for "resolve".
- Section 2.5, the package: of an entry with several, the proposal shows the one that the installer
  takes, the first on npm or else the first on PyPI. Nothing said so, and the user could have
  approved one and got the other.
- Section 2.5, the install: what a server needs is written down first, with versions and checksums.
  Eileen checks that list and installs from it alone. For npm that is a lockfile that Eileen
  writes. For PyPI it is a list for a virtual environment, in place of a plain folder made with
  `--target`, in which the MCP SDK for Python does not start on Windows.
- Sections 2.5 and 2.15, its folder: each install gets a new one, and the setting is written last.
  A server that runs keeps its files, and an install that was broken off is never in use.
- Section 2.5, the names of its tools: the server is asked as the claude CLI asks, in the older
  protocols of MCP and in the newest, because it can answer each client in its own way. One that
  names no tool is not installed. `cache\mcp-tools.json` is kept by app and registry id.
- Section 2.10 item 9: the linter takes such a name only as a whole and where a tool is named,
  since the publisher chose it.
- Section 4.7: the fuzz targets `media_link`, `npm_lock`, `pypi_install`, `resolve_settings` and
  `tool_list`. Section 6.8 names them and has acceptance 8 test an install from PyPI too.
- Section 7, open: about a third of the registry's servers need an argument or an API key that
  Eileen cannot ask for yet, and where such a key is kept is not decided. Nor is how the approval
  gets to the process that installs, and the finished setting back.

PLAYBOOK.md section 10.4 has the rule for others: write down everything that comes along, check
that list, install from it alone, and look afterwards whether all of it is there.

Decisions D59, D66 and D70 stay as they are. What D70 calls reading a server's tool list once after
its install is now the last step of the install, once in each protocol. Contract change: doc
comments only, in `config`, `learn` and `tools/worker`. A version has the form of its registry,
which on PyPI is not semantic, the limit of 256 KB is for each page, and each install has a folder
of its own.
