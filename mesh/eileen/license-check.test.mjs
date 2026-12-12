import test from 'node:test'
import assert from 'node:assert/strict'
import { execFileSync, spawnSync } from 'node:child_process'
import { existsSync, readFileSync, realpathSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { allowList, entryLine, review } from './license-check.mjs'
import { allowed } from './audit.mjs'

const allow = new Set(['MIT', 'Zlib'])
const mpl = { version: '1.0.0', license: 'MPL-2.0', integrity: 'sha512-a' }
const lock = packages => ({ packages: { '': { name: 'fixture' }, ...packages } })

test('read the allow list from the parent repository and not its exceptions', () => {
  const toml = '[graph]\nall-features = true\n\n[licenses]\n# Permissive only\nallow = [\n  "MIT",\n' +
    '  "IJG",                            # attribution in NOTICE\n]\nexceptions = [\n' +
    '  { crate = "webpki-roots", allow = ["CDLA-Permissive-2.0"] },\n]\n\n[bans]\nallow = ["other"]\n'
  assert.deepEqual([...allowList(toml)], ['MIT', 'IJG'])
  assert.throws(() => allowList('[bans]\nallow = ["MIT"]\n'))
})

test('a seeded AGPL dependency fails even when the review list names it', () => {
  const agpl = { version: '2.0.0', license: 'AGPL-3.0-only', integrity: 'sha512-b' }
  const result = review([['tool/package-lock.json', lock({ 'node_modules/copyleft': agpl })]], allow,
    new Set([entryLine('tool/package-lock.json', 'node_modules/copyleft', agpl)]))
  assert.match(result.problems.join('\n'), /^Remove tool\/package-lock\.json node_modules\/copyleft \(AGPL-3\.0-only\)/m)
  assert.deepEqual(result.pending, [])
})

test('only reviewed upstream entries pass, at the version and tarball recorded', () => {
  const file = 'cli/package-lock.json'
  const recorded = new Set([entryLine(file, 'node_modules/kept', mpl)])
  const clean = review([[file, lock({ 'node_modules/kept': mpl, 'node_modules/mit': { license: 'MIT' } })]], allow, recorded)
  assert.deepEqual(clean.problems, [])
  assert.equal(clean.entries, 3)
  const bumped = review([[file, lock({ 'node_modules/kept': { ...mpl, version: '1.0.1', integrity: 'sha512-c' } })]], allow, recorded)
  assert.equal(bumped.problems.length, 2)
  assert.match(bumped.problems[0], /^Review cli\/package-lock\.json node_modules\/kept \(MPL-2\.0\)/)
  assert.match(bumped.problems[1], /^Drop the stale line/)
  const added = review([[file, lock({ 'node_modules/kept': mpl, 'node_modules/new': { license: 'BlueOak-1.0.0' } })]], allow, recorded)
  assert.deepEqual(added.problems, [`Review ${file} node_modules/new (BlueOak-1.0.0), then record it in eileen/license-review.txt`])
})

test('the mirror in audit.mjs matches the parent repository\'s deny.toml', t => {
  const root = fileURLToPath(new URL('../', import.meta.url))
  const top = execFileSync('git', ['rev-parse', '--show-toplevel'], { cwd: root, encoding: 'utf8' }).trim()
  const deny = join(top, 'deny.toml')
  if (realpathSync(top) === realpathSync(root) || !existsSync(deny)) return t.skip('not inside a parent repository')
  assert.deepEqual(allowList(readFileSync(deny, 'utf8')), allowed)
})

test('the kept lockfiles pass against the review list', () => {
  const script = fileURLToPath(new URL('license-check.mjs', import.meta.url))
  const result = spawnSync(process.execPath, [script], { encoding: 'utf8' })
  assert.equal(result.status, 0, result.stderr)
  assert.match(result.stdout, /^Checked \d+ entries in \d+ npm lockfiles/)
})
