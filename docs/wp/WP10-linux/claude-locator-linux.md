# wp10/claude-locator-linux

## Progress

- `wp10/claude-locator-linux`, #847 (amendment to WP3's `eileen-harness` and one function of WP2's
  `eileen-cli`): on Unix the search for `claude` goes on after `PATH` and `~/.local/bin` to the
  `bin/` of the npm prefix `NPM_CONFIG_PREFIX` names and to nvm's node versions, so a run started
  at sign-in finds an npm `claude` its `PATH` lacks. In nvm's folder (`NVM_DIR`, else `~/.nvm`) the
  version `alias/default` leads to comes first, then the others from the newest, eight in all. A
  variable counts only when it names an absolute folder, and a `claude` found there is passed over
  and named when a user other than this one and root could change it, a link that leads to it or a
  folder either lies in. When no `claude` is found, or none is usable, the run's `harness.unset`
  warning and `eileen doctor claude` name the native installer off Windows. It closes point 31 of
  Findings for other packages in [WP10-linux.md](../WP10-linux.md), which gives npm's measured
  global layout and two leads it leaves to WP3. It advances BUILD.md 6.12 acceptance 3, the brain
  answer and the Claude job, by one install more that they start from; nothing is checked on Ubuntu
  26.04. The choices are WP10's: these folders after `~/.local/bin`, so no answer the search gave
  changes; nvm's default before its newest; and the check of who can change what is found. Merged
  under the owner's word of 2026-12-20 that an amendment may merge once its checks pass; not an
  owner decision, and open to the owner's word.
