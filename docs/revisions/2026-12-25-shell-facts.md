# Which repository gets no fact about git

`amend/shell-facts`, 2026-12-25, for acceptance 10 of WP2. The runtime now looks up where the paths
of a worker's shell line lead and which repository each of its git commands uses
(`eileen_runtime::paths::shell`). Building it added this to the plan:

- "Git runs code too" in section 2.12 says which repository gets no fact, so that the user is asked:
  one of which nobody can say for certain which one git uses, and one in the job's folders that has
  its files, its objects or its branches somewhere else. The second would show what is not the job's
  under a name that is: with `extensions.refStorage` git 2.54 lists the branches of another
  repository.
- The settings of a submodule count like those of the repository around it, because `git status` runs
  the filters that they name. That a repository has a submodule does not count.
- One of the known limits there says why it is small: a filter of a nested repository that only git's
  index knows is named under that repository's `.git`, where every write needs the user's yes.
- Section 4.7 and acceptance 9 of WP2 name the fuzz target `shell_facts`. A `.git` file, a `HEAD`, a
  `commondir` and git's settings are read before the user has said yes to anything, and a job can
  write some of them.
