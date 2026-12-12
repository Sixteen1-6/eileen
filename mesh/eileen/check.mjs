// The fork's Node lane. The subtree importer checks tree equality in the parent.
import { execFileSync } from 'node:child_process'
import { readdirSync, readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { join } from 'node:path'
import { audit } from './audit.mjs'
import { licenseCheck } from './license-check.mjs'

const root = fileURLToPath(new URL('../', import.meta.url))
const doc = readFileSync(join(root, 'EILEEN.md'), 'utf8')
const pin = doc.match(/OpenHarness main `([a-f0-9]{40})`/)?.[1]
if (!pin) throw new Error('Missing upstream revision in EILEEN.md')
const changes = execFileSync('git', ['diff', '--no-renames', '--name-status', '--diff-filter=DM', pin, '--', '.'],
  { cwd: root, encoding: 'utf8' })
const edits = doc.split('## Edited upstream files\n')[1].split('## Upstream hosts\n')[0]
const removals = doc.split('## Removed paths\n')[1].split('## Edited upstream files\n')[0]
for (const line of changes.trimEnd().split('\n')) {
  const [kind, path] = line.split('\t')
  if (path.startsWith('cli/src/lib/e2ee/')) throw new Error('Encryption changed in ' + path)
  if (!(kind === 'D' ? removals : edits).includes('- `' + path + '`\n')) throw new Error('Missing from EILEEN.md ' + path)
}

audit()
licenseCheck()
function npm(...args) {
  execFileSync('npm', args, { cwd: join(root, 'cli'), stdio: 'inherit', shell: process.platform === 'win32' })
}
npm('ci')
npm('run', 'build')
const tests = readdirSync(join(root, 'eileen')).filter(file => file.endsWith('.test.mjs')).map(file => join('eileen', file))
execFileSync(process.execPath, ['--test', ...tests], { cwd: root, stdio: 'inherit' })
npm('run', 'typecheck')
npm('test')
