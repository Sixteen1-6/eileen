import { test } from 'node:test'
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { copyFileSync, existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'

const file = path => new URL('../' + path, import.meta.url)
const read = path => readFileSync(file(path), 'utf8')

test('the excluded distributions and dependency pins stay out of Mesh', () => {
  for (const path of [
    'backend', 'website', 'store/viewers/film-viewer', 'store/agents/openmontage',
    'store/agents/blender', 'store/agents/circuitjs', 'store/agents/comfy-mcp/upstream.lock.json',
    'store/agents/simskill/toolchain/build-sumo.sh',
  ]) assert.equal(existsSync(file(path)), false, path)
  assert.doesNotMatch(read('store/agents/simskill/upstream.lock.json'), /sumo/i)
  assert.doesNotMatch(read('store/agents/strudel/package-lock.json'), /@strudel/)
  assert.doesNotMatch(read('store/agents/yosys/toolchain/setup.sh'), /oss-cad-suite-build/)
  const covers = 'desktop/assets/store/covers/'
  for (const item of JSON.parse(read(covers + 'sources.json'))) {
    assert.doesNotMatch(item.license ?? '', /GPL|CC BY/i)
    assert.ok(existsSync(file(covers + item.asset)), item.asset)
  }
})

test('the local Comfy starter runs without the upstream distribution', t => {
  const workspace = mkdtempSync(join(tmpdir(), 'mesh-comfy-'))
  t.after(() => rmSync(workspace, { recursive: true, force: true }))
  const folder = 'store/agents/comfy-mcp/'
  copyFileSync(file(folder + 'template/studio.json'), join(workspace, 'studio.json'))
  execFileSync('python3', ['-B', fileURLToPath(file(folder + 'toolchain/workflow.py')), 'generate'], {
    cwd: workspace, env: { ...process.env, HARNESS_WORKSPACE: workspace },
  })
  const result = JSON.parse(readFileSync(join(workspace, 'out/latest.json'), 'utf8'))
  assert.deepEqual(result.upstream, [])
  assert.ok(result.artifacts.length)
})

// Upstream's deviceAck.spec.ts compares against a third copy in the server.
test('the two kept clients agree with the daemon on device acknowledgement vectors', () => {
  const vectors = read('cli/src/lib/e2ee/deviceAck.vectors.json')
  for (const app of ['mobile', 'desktop']) {
    assert.equal(read(app + '/test/viewer/deviceAck.vectors.json'), vectors)
  }
})
