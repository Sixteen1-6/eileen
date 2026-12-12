import { test } from 'node:test'
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { mkdtempSync, rmSync } from 'node:fs'
import { join } from 'node:path'
import { tmpdir } from 'node:os'

export function cliProcess(args, extra = {}) {
  const home = mkdtempSync(join(tmpdir(), 'mesh-'))
  try {
    return spawnSync(process.execPath, args, {
      env: { HOME: home, USERPROFILE: home, PATH: process.env.PATH, ADAPTER_DATA_DIR: join(home, 'data'), ...extra },
      cwd: new URL('../cli/', import.meta.url), encoding: 'utf8', timeout: 15000,
    })
  } finally {
    rmSync(home, { recursive: true, force: true })
  }
}

test('the ordinary CLI build uses the offline defaults even with old updater preferences', () => {
  const read = ['--input-type=module', '-e', "import {env} from './dist/config/env.js'; console.log(JSON.stringify(env))"]
  const result = cliProcess(read, { HARNESS_STORE_CATALOG_URL: 'https://catalog.example', ADAPTER_UPDATE_DISABLE: 'false', ADAPTER_UPDATE_URL: 'https://example.invalid' })
  assert.equal(result.status, 0, result.stderr)
  const env = JSON.parse(result.stdout)
  assert.equal(env.HARNESS_STORE_CATALOG_URL, undefined)
  for (const key of ['BACKEND_WS_URL', 'WEB_URL', 'ADAPTER_UPDATE_URL', 'ADAPTER_RUNTIME_METADATA_URL',
    'ADAPTER_GRID_RUNTIME_METADATA_URL', 'CABLE_STT_PATH', 'CABLE_FW_MANIFEST_URL', 'ORI_VOICE_ROUTE_MODEL', 'VOICE_ROUTE_MODEL']) {
    assert.equal(env[key], '', key)
  }
  for (const key of ['ADAPTER_UPDATE_DISABLE', 'CABLE_DISABLE', 'CABLE_FW_DISABLE', 'DISABLE_GRID_INSTALL']) {
    assert.equal(env[key], true, key)
  }
  const relay = 'wss://relay.example:9123'
  assert.equal(JSON.parse(cliProcess(read, { BACKEND_WS_URL: relay }).stdout).BACKEND_WS_URL, relay)
})

test('the unbundled daemon can load its local services', () => {
  const result = cliProcess(['--input-type=module', '-e', "await import('./dist/services/inline.js')"])
  assert.equal(result.status, 0, result.stderr)
})
