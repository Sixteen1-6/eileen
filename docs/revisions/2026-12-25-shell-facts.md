# What the facts about git do not see

`amend/shell-facts`, 2026-12-25, for acceptance 10 of WP2. The runtime now looks up where the paths
of a worker's shell line lead and which repository each of its git commands uses
(`eileen_runtime::paths::shell`). Building it added this to the plan:

- "Git runs code too" in section 2.12 names two limits of the facts about git. Both were seen with
  git 2.54: git runs a program, or a hook out of the job's folder, that only the user's own
  `~/.gitconfig` names, and `git status` one that is named by a repository which only git's index
  knows. Neither is looked for. Reading the user's own settings would mean to follow every file
  they include, and the index of a large repository is too long to read before each command.
- The same place says which repository gets no fact, and names more settings that start a program:
  `gpg.ssh.defaultKeyCommand`, an editor, and the `core.sshCommand`, `core.askPass` and
  `credential.helper` that git-lfs fetches with. Each was seen to run with git 2.54 and git-lfs 3.8.
  Not counted are the spellings of them that many repositories have and that look for no code in the
  job's folder, or git would be asked about in all of those once a job has read from outside.
- Section 4.7 and acceptance 9 of WP2 name the fuzz target `shell_facts`. A `.git` file, a `HEAD`, a
  `commondir` and git's settings are read before the user has said yes to anything, and a job can
  write some of them.
