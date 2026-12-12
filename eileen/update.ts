// Run in the fork. No fetching, pushing, or changing a branch during replay.
import { execFileSync, spawnSync } from 'node:child_process'
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'

function git(cwd: string, ...args: string[]) {
  return execFileSync('git', args, { cwd, encoding: 'utf8' }).trim()
}

export function replay(root: string, revision: string) {
  if (!/^[a-f0-9]{7,40}$/i.test(revision)) throw new Error('Supply a local upstream commit SHA')
  const next = git(root, 'rev-parse', '--verify', revision + '^{commit}')
  const pin = git(root, 'show', 'eileen:EILEEN.md').match(/OpenHarness main `([a-f0-9]{40})`/)?.[1]
  if (!pin) throw new Error('Missing upstream revision in EILEEN.md')
  git(root, 'merge-base', '--is-ancestor', pin, 'eileen')
  git(root, 'merge-base', '--is-ancestor', pin, next)
  const patches = git(root, 'rev-list', '--reverse', pin + '..eileen').split('\n')
  const tree = mkdtempSync(join(root, '.eileen-replay-'))
  git(root, 'worktree', 'add', '--quiet', '--detach', tree, next)
  const conflicts: string[] = []
  for (const patch of patches) {
    const picked = spawnSync('git', ['cherry-pick', '--no-gpg-sign', patch], { cwd: tree })
    if (picked.status === 0) continue
    const subject = git(root, 'show', '-s', '--format=%s', patch)
    const files = git(tree, 'diff', '--name-only', '--diff-filter=U').split('\n').join(', ')
    conflicts.push(subject + ' (' + (files || 'empty or failed patch') + ')')
    // Continue on the detached worktree so the review covers the entire series.
    git(tree, 'cherry-pick', '--abort')
  }
  if (!conflicts.length) {
    const file = join(tree, 'EILEEN.md')
    writeFileSync(file, readFileSync(file, 'utf8').replace(pin, next))
    git(tree, 'add', 'EILEEN.md')
    git(tree, 'commit', '--amend', '--no-edit', '--no-gpg-sign', '--quiet')
  }
  return { tree, conflicts }
}

if (process.argv[1] && pathToFileURL(process.argv[1]).href === import.meta.url) {
  const { tree, conflicts } = replay(git(process.cwd(), 'rev-parse', '--show-toplevel'), process.argv[2])
  console.log('Detached review worktree', tree)
  if (conflicts.length) {
    for (const conflict of conflicts) console.error('Review', conflict)
    process.exitCode = 1
  } else {
    execFileSync(process.execPath, ['eileen/check.mjs'], { cwd: tree, stdio: 'inherit' })
  }
}
