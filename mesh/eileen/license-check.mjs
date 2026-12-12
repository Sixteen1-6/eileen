// Eileen's Node lane runs this from the parent repository as
// `node mesh/eileen/license-check.mjs`. It needs no git history, so it works in
// a shallow checkout where the pinned upstream commit is absent.
import { execFileSync } from 'node:child_process'
import { existsSync, readFileSync, realpathSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { allowed, auditLicenses } from './audit.mjs'

const root = fileURLToPath(new URL('../', import.meta.url))
const reviewPath = 'eileen/license-review.txt'
// Device firmware, OS images and evaluation fixtures stay out of every build.
const outside = /^(?:device-app|devices|os|cli\/evals)\//
const blocked = /\b(?:[AL]?GPL|EPL-2\.0)\b/i
const header = [
  '# npm entries outside the allow list, kept from upstream for license review (EILEEN.md, "Licensing and checks").',
  '# Tab-separated: lockfile, package path, version, license, integrity. `node eileen/license-check.mjs --record` rewrites it.',
]

// [licenses].allow in a cargo-deny configuration.
export function allowList(denyToml) {
  const text = denyToml.replace(/#.*$/gm, '')
  const section = text.split(/^\[licenses\][ \t]*$/m)[1]?.split(/^\[/m)[0] ?? ''
  const list = section.match(/^allow\s*=\s*\[([^\]]*)\]/m)?.[1]
  if (list === undefined) throw new Error('deny.toml has no [licenses] allow list')
  return new Set([...list.matchAll(/"([^"]+)"/g)].map(match => match[1]))
}

// One line per entry, so a new version or a changed tarball needs a new review.
export function entryLine(file, dependency, pkg) {
  return [file, dependency, pkg.version ?? '', pkg.license || 'undeclared', pkg.integrity ?? pkg.resolved ?? ''].join('\t')
}

export function review(locks, allow, recorded) {
  const problems = []
  const pending = []
  let entries = 0
  for (const [file, lock] of locks) {
    entries += Object.keys(lock.packages).length
    for (const dependency of auditLicenses(lock, allow)) {
      const pkg = lock.packages[dependency]
      const line = entryLine(file, dependency, pkg)
      const name = file + ' ' + dependency + ' (' + (pkg.license || 'undeclared') + ')'
      if (blocked.test(pkg.license ?? '')) problems.push('Remove ' + name + ': Eileen does not ship this license')
      else if (!recorded.has(line)) problems.push('Review ' + name + ', then record it in ' + reviewPath)
      if (!blocked.test(pkg.license ?? '')) pending.push(line)
    }
  }
  for (const line of recorded) {
    if (!pending.includes(line)) problems.push('Drop the stale line from ' + reviewPath + ': ' + line.split('\t').slice(0, 3).join(' '))
  }
  return { entries, problems, pending }
}

function lockfiles() {
  const tracked = execFileSync('git', ['ls-files', '-z', '--', '.'], { cwd: root, encoding: 'utf8', maxBuffer: 16 << 20 })
  return tracked.split('\0').filter(path => /(^|\/)package-lock\.json$/.test(path) && !outside.test(path))
    .map(path => [path, JSON.parse(readFileSync(join(root, path), 'utf8'))])
}

// Inside Eileen this tree is the parent's mesh/ folder: use the parent's list.
function source() {
  const top = execFileSync('git', ['rev-parse', '--show-toplevel'], { cwd: root, encoding: 'utf8' }).trim()
  const deny = join(top, 'deny.toml')
  if (realpathSync(top) === realpathSync(root) || !existsSync(deny)) return { allow: allowed, name: 'eileen/audit.mjs' }
  return { allow: allowList(readFileSync(deny, 'utf8')), name: deny }
}

export function licenseCheck(record = false) {
  const { allow, name } = source()
  const file = join(root, reviewPath)
  const recorded = new Set(existsSync(file)
    ? readFileSync(file, 'utf8').split('\n').filter(line => line && !line.startsWith('#')) : [])
  const locks = lockfiles()
  const result = review(locks, allow, record ? new Set() : recorded)
  if (record) {
    const fatal = result.problems.filter(problem => problem.startsWith('Remove '))
    if (fatal.length) throw new Error(fatal.join('\n'))
    writeFileSync(file, [...header, ...result.pending.sort()].join('\n') + '\n')
    console.log(`Recorded ${result.pending.length} entries in ${reviewPath}`)
    return
  }
  for (const line of result.pending) console.warn('Upstream license needs review: ' + line.split('\t').slice(0, 4).join(' '))
  if (result.problems.length) throw new Error(result.problems.join('\n'))
  console.log(`Checked ${result.entries} entries in ${locks.length} npm lockfiles against ${name}` +
    ` (${result.pending.length} upstream entries need license review)`)
}

if (process.argv[1] && pathToFileURL(process.argv[1]).href === import.meta.url) licenseCheck(process.argv.includes('--record'))
