import { execFileSync } from 'node:child_process'
import { readFileSync, lstatSync } from 'node:fs'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { join } from 'node:path'
import { companyHost } from './settings.mjs'

const root = fileURLToPath(new URL('../', import.meta.url))
const domains = [['autonomous', 'ai'], ['autonomousdev', 'xyz'], ['deepgram', 'com']]
const bucket = ['s3', 'autonomous', 'upgrade', '3'].join('-')
const names = new RegExp('(?:[a-z0-9-]{1,63}\\.){0,10}(?:' + domains.map(d => d.join('\\.')).join('|') +
  ')\\b|' + bucket + '|autonomous-code-prod-shard-[a-z0-9.-]+\\.mongodb\\.net', 'gi')

export function hostsIn(text) {
  const normalized = text.replace(/\\+\.|%2e/gi, '.')
  const result = new Set()
  for (const match of normalized.matchAll(/\b[a-z][a-z0-9+.-]{0,31}:\/\/(?:[^\s/@]+@)?(\[[0-9a-f:]+\]|[a-z0-9][a-z0-9.-]*)/gi)) {
    result.add(match[1].toLowerCase())
  }
  if (/autonomous|deepgram/i.test(normalized)) {
    for (const match of normalized.matchAll(names)) result.add(match[0].toLowerCase())
  }
  return result
}

// Mirror [licenses].allow in the parent project's deny.toml. Only flat SPDX
// expressions occur in these locks. Flag anything more complex for review.
export const allowed = new Set([
  'MIT', 'MIT-0', 'Apache-2.0', 'Apache-2.0 WITH LLVM-exception', 'BSD-2-Clause',
  'BSD-3-Clause', 'ISC', 'Zlib', '0BSD', 'Unicode-3.0', 'Unlicense', 'CC0-1.0',
  'BSL-1.0', 'IJG',
])

export function auditLicenses(lock, allow = allowed) {
  const issues = []
  for (const [path, pkg] of Object.entries(lock.packages)) {
    if (!path || pkg.link) continue
    // A dual-licensed library like jszip can ship under its MIT alternative.
    const expression = (pkg.license ?? '').replace(/^\(([^()]+)\)$/, '$1')
    const choices = expression.split(' OR ')
    if (!choices.some(choice => choice.split(' AND ').every(term => allow.has(term)))) issues.push(path)
  }
  return issues
}

export function audit(verbose = false) {
  const hosts = new Set()
  const problems = []
  const pin = readFileSync(join(root, 'EILEEN.md'), 'utf8').match(/OpenHarness main `([a-f0-9]{40})`/)?.[1]
  if (!pin) throw new Error('Missing upstream revision in EILEEN.md')
  let entries = 0
  let inherited = 0
  const tracked = execFileSync('git', ['ls-files', '-z', '--', '.'], { cwd: root, encoding: 'utf8', maxBuffer: 16 << 20 })
  for (const path of tracked.split('\0')) {
    if (!path || /(^|\/)(?:\.env(?!\.example)|credentials\.|id_rsa)|\.(?:p12|pem|key|keystore)$/i.test(path)) continue
    const file = join(root, path)
    if (!lstatSync(file).isFile()) continue
    const data = readFileSync(file)
    if (data.subarray(0, 8192).includes(0)) continue
    const text = data.toString()
    // Keep device firmware, OS images and evaluation fixtures out of the build.
    if (path.endsWith('/package-lock.json') && !/^(?:device-app|devices|os|cli\/evals)\//.test(path)) {
      const lock = JSON.parse(text)
      const flagged = auditLicenses(lock)
      // Report the inherited blockers separately. A change to any flagged
      // package must be reviewed, including a version or integrity change.
      const previous = flagged.length && execFileSync('git', ['show', pin + ':' + path],
        { cwd: root, encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] })
      const original = previous ? JSON.parse(previous).packages : {}
      for (const dependency of flagged) {
        const pkg = lock.packages[dependency]
        const issue = path + ' ' + dependency + ' (' + (pkg.license || 'undeclared') + ')'
        if (/\b(?:[AL]?GPL|EPL-2\.0)\b/i.test(pkg.license) ||
            JSON.stringify(pkg) !== JSON.stringify(original[dependency])) {
          problems.push('Check license in ' + issue)
        } else {
          inherited++
          console.warn('Upstream license needs review: ' + issue)
        }
      }
      entries += Object.keys(lock.packages).length
    }
    if (!text.includes('://') && !/autonomous|deepgram/i.test(text)) continue
    for (const host of hostsIn(text)) {
      hosts.add(host)
      if (companyHost(host)) problems.push(`${path} uses ${host}`)
    }
  }
  if (verbose) console.log([...hosts].sort().join('\n'))
  if (problems.length) throw new Error(problems.join('\n'))
  console.log(`Checked ${hosts.size} host names and ${entries} npm lockfile entries (${inherited} upstream entries need license review)`)
}

if (process.argv[1] && pathToFileURL(process.argv[1]).href === import.meta.url) audit(process.argv.includes('--hosts'))
