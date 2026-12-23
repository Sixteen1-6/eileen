# wp10/open-linux-code-files

## Progress

- `wp10/open-linux-code-files`, #846 (amendment of BUILD.md section 2.7 and WP6's `eileen-apps`):
  `apps_open_path` asks on the HUD before it opens a Linux file that runs code or opens a file
  with a Linux app that runs it, and no setting approves a scheme that reaches files or installs
  software there (Findings for other packages in [WP10-linux.md](../WP10-linux.md), point 23,
  closed; point 9 now names the method the execute bit needs). Tests: `eileen-apps
  open::linux::tests`, eight, a property test that no entry lowers a tier among them, and
  `open::tests::the_strictest_name_a_path_reaches_decides`. It advances BUILD.md 6.12 acceptance 3
  only in that slice S1's Claude job may open a file: nothing calls the rule in a running Eileen
  yet. The choices are WP10's: Linux's entries on every OS, at the cost that a snapshot test's
  `.snap` file asks too, on Windows and macOS as well; the names of the apps, which no list of
  Ubuntu's gives; shell scripts listed though GNOME opens them in its editor, as `.ps1` is, and
  other languages' sources left out; a desktop entry at tier 2 whatever it names; an app named by
  its desktop entry's file name judged as the app, by the id's last part and word too; `ssh:`
  refused with the rest of GVfs' schemes, and `appstream:`, which only shows an app's page, left
  to the user's setting; and the strictest name deciding. Merged under the owner's word of
  2026-12-20 that an amendment may merge once its checks pass; not an owner decision, and open to
  the owner's word.
