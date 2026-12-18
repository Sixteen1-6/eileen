import test from 'node:test'
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { tmpdir } from 'node:os'
import { replay } from './update.ts'

test('replay reports each conflicting patch and leaves the owner’s branch alone', t => {
  const root = mkdtempSync(join(tmpdir(), 'mesh-replay-'))
  t.after(() => rmSync(root, { force: true, recursive: true }))
  const git = (...args) => execFileSync('git', args, { cwd: root, encoding: 'utf8' }).trim()
  const commit = (file, value) => {
    writeFileSync(join(root, file), value)
    git('add', file)
    git('commit', '-qm', value)
    return git('rev-parse', 'HEAD')
  }
  git('init', '-q', '-b', 'main')
  git('config', 'user.name', 'Test')
  git('config', 'user.email', 'test@example.invalid')
  git('config', 'commit.gpgsign', 'false')
  commit('one', 'first')
  const base = commit('two', 'second')
  git('switch', '-qc', 'eileen')
  commit('EILEEN.md', 'OpenHarness main `' + base + '`')
  commit('one', 'prune one')
  const head = commit('two', 'prune two')
  git('switch', '-q', 'main')
  commit('one', 'new one')
  const next = commit('two', 'new two')
  git('switch', '-q', 'eileen')
  const clean = replay(root, base)
  assert.deepEqual(clean.conflicts, [])
  assert.equal(git('-C', clean.tree, 'rev-parse', 'HEAD^{tree}'), git('rev-parse', 'eileen^{tree}'))
  const result = replay(root, next)
  assert.deepEqual(result.conflicts, ['prune one (one)', 'prune two (two)'])
  assert.equal(git('rev-parse', 'eileen'), head)
  assert.equal(git('rev-parse', 'main'), next)
  assert.throws(() => replay(root, 'main'))
})
