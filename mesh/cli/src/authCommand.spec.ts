import { spawn, spawnSync } from 'child_process'
import { createServer, type Server } from 'http'
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from 'fs'
import { tmpdir } from 'os'
import { join } from 'path'
import { fileURLToPath } from 'url'
import { afterEach, describe, expect, it } from 'vitest'
import { useBundledCli } from './__fixtures__/bundledCli.js'
import { b64d, b64e, fingerprint, newIdentity } from './lib/e2ee/core.js'
import { listenLocalSocket, localSocketPath } from './lib/localSocket.js'

const CLI_ROOT = fileURLToPath(new URL('..', import.meta.url))
// The computer's name is macOS's to give, which a test cannot set: the bundle names it with a fake.
const cli = useBundledCli({ stubs: { 'lib/computerName.ts': fileURLToPath(new URL('./__fixtures__/computerNameFake.ts', import.meta.url)) } })
const FP = /^[0-9A-F]{4}(·[0-9A-F]{4}){3}$/
const dirs: string[] = []
const servers: Server[] = []

afterEach(async () => {
  for (const dir of dirs.splice(0)) rmSync(dir, { recursive: true, force: true })
  for (const server of servers.splice(0)) {
    // http.Server#close() only stops NEW connections — it waits forever for any keep-alive socket the
    // CLI's own `fetch` left open (undici pools connections for reuse) unless those are force-closed too.
    server.closeAllConnections?.()
    await new Promise<void>((resolve) => server.close(() => resolve()))
  }
})

function tempRoot(): string {
  const root = mkdtempSync(join(tmpdir(), 'harness-cli-auth-'))
  dirs.push(root)
  return root
}

function seedSession(root: string, opts: { expiresInMs?: number; overrides?: Record<string, unknown> } = {}): void {
  const authDir = join(root, 'auth')
  mkdirSync(authDir, { recursive: true })
  writeFileSync(join(authDir, 'session.json'), JSON.stringify({
    version: 1,
    accessToken: 'tok_seeded',
    refreshToken: 'refresh_seeded',
    expiresAt: Date.now() + (opts.expiresInMs ?? 60 * 60_000), // an hour out — accessToken() must not attempt a refresh
    autonomousEnv: 'prod',
    computerId: 'a'.repeat(32),
    machineId: 'm_seeded',
    updatedAt: Date.now(),
    ...opts.overrides,
  }))
}

/** A session.json that is not valid JSON (a write cut off by a crash): a sign-in or a sign-out by hand sets it aside. */
const TORN_SESSION = '{"version":1,"accessTok'
function seedTornSession(root: string): void {
  mkdirSync(join(root, 'auth'), { recursive: true })
  writeFileSync(join(root, 'auth', 'session.json'), TORN_SESSION)
}

function envFor(root: string, backendUrl?: string): NodeJS.ProcessEnv {
  return {
    ...process.env,
    HOME: root,
    HARNESS_AUTH_DIR: join(root, 'auth'),
    ADAPTER_DATA_DIR: join(root, 'data'),
    ADAPTER_RUNTIME_DIR: join(root, 'runtime'),
    ADAPTER_CLI_DIR: join(root, 'cli'),
    ADAPTER_COMPUTER_ID_FILE: join(root, 'computer-id'),
    ADAPTER_UPDATE_DISABLE: 'true',
    // Sign-in should exercise the fake backend, never a developer's Grid binary or its installer.
    HARNESS_GRID_BIN: join(root, 'grid-unavailable'),
    DISABLE_GRID_INSTALL: 'true',
    ...(backendUrl ? { BACKEND_WS_URL: backendUrl } : {}),
  }
}

/** A `grid` that records every call it gets, at the path [envFor] hands the child — for pinning that
 *  signing in to Harness runs none. Returns where the calls land (absent while there were none). */
function recordingGrid(root: string): string {
  const calls = join(root, 'grid-calls')
  writeFileSync(join(root, 'grid-unavailable'), `#!/bin/sh\necho "$*" >> '${calls}'\nexit 0\n`, { mode: 0o755 })
  return calls
}

function runSync(root: string, args: string[], backendUrl?: string) {
  return spawnSync(process.execPath, [cli(), ...args], {
    cwd: CLI_ROOT,
    encoding: 'utf8',
    env: envFor(root, backendUrl),
  })
}

/** Async spawn — REQUIRED (not spawnSync) whenever the child talks back to a fake backend hosted in
 *  this same test process: spawnSync blocks this process's entire event loop until the child exits,
 *  so a fake server living here could never answer the child's request and the pair would deadlock. */
function runAsync(root: string, args: string[], backendUrl?: string): Promise<{ status: number | null; stdout: string; stderr: string }> {
  return new Promise((resolve) => {
    const child = spawn(process.execPath, [cli(), ...args], { cwd: CLI_ROOT, env: envFor(root, backendUrl) })
    let stdout = ''
    let stderr = ''
    child.stdout.on('data', (c: Buffer) => { stdout += c.toString() })
    child.stderr.on('data', (c: Buffer) => { stderr += c.toString() })
    child.once('exit', (status) => resolve({ status, stdout, stderr }))
  })
}

/** A minimal fake backend for the two `/api/auth/*` + resolve-computer calls `harness login`/
 *  `auth status` make — real network shape, canned answers, so the CLI's own code runs unmodified.
 *  `routes` stubs any other path (the QR sign-in's `/api/auth/qr/*`). A handler may answer with a
 *  promise, so a test can hold a step open. `calls` records every request in arrival order. */
/** A route's refusal, answered as the backend's own error envelope with [status]. */
class Refusal { constructor(readonly status: number, readonly code: string, readonly message: string) {} }

function fakeBackend(handlers: {
  authorizeNative?: (body: any) => any
  exchange?: (body: any) => any
  resolveComputer?: (body: any) => any
  routes?: Record<string, (body: any) => unknown | Promise<unknown>>
}): Promise<{ server: Server; base: string; calls: Array<{ url: string; body: unknown }> }> {
  const calls: Array<{ url: string; body: unknown }> = []
  return new Promise((resolve) => {
    const server = createServer((req, res) => {
      let raw = ''
      req.on('data', (c) => { raw += c })
      req.on('end', () => {
        const body = raw ? JSON.parse(raw) : {}
        calls.push({ url: req.url ?? '', body })
        const send = (data: unknown): void => {
          if (data instanceof Refusal) {
            res.writeHead(data.status, { 'content-type': 'application/json' })
            res.end(JSON.stringify({ success: false, error: { code: data.code, message: data.message } }))
            return
          }
          res.writeHead(200, { 'content-type': 'application/json' })
          res.end(JSON.stringify({ success: true, data }))
        }
        const answer = (h: (body: any) => unknown): void => { void Promise.resolve(h(body)).then(send) }
        if (req.url === '/api/auth/authorize-native' && handlers.authorizeNative) { answer(handlers.authorizeNative); return }
        if (req.url === '/api/auth/exchange' && handlers.exchange) { answer(handlers.exchange); return }
        if (req.url === '/api/machines/resolve-computer' && handlers.resolveComputer) { answer(handlers.resolveComputer); return }
        const route = req.url ? handlers.routes?.[req.url] : undefined
        if (route) { answer(route); return }
        res.writeHead(404, { 'content-type': 'application/json' })
        res.end(JSON.stringify({ success: false, error: { message: 'not stubbed' } }))
      })
    })
    servers.push(server)
    server.listen(0, '127.0.0.1', () => {
      const address = server.address()
      const port = typeof address === 'object' && address ? address.port : 0
      resolve({ server, base: `http://127.0.0.1:${port}`, calls })
    })
  })
}

/** Resolves [value] after [ms] — a backend step that takes a moment, so a test can act inside it. */
function later<T>(ms: number, value: T): Promise<T> {
  return new Promise((resolve) => setTimeout(() => resolve(value), ms))
}

const identityFile = (root: string): string => join(root, 'data', 'e2e', 'identity.json')

/** This machine's device key, as the daemon would have written it; returns its fingerprint. */
function seedIdentity(root: string): { pub: string; fp: string } {
  const id = newIdentity()
  mkdirSync(join(root, 'data', 'e2e'), { recursive: true })
  writeFileSync(identityFile(root), JSON.stringify({ priv: b64e(id.priv), pub: b64e(id.pub) }))
  return { pub: b64e(id.pub), fp: fingerprint(id.pub) }
}

/** The fingerprint of whatever identity.json holds now. */
function fingerprintOnDisk(root: string): string {
  const raw = JSON.parse(readFileSync(identityFile(root), 'utf8')) as { pub: string }
  return fingerprint(b64d(raw.pub))
}

/** The account's device log as this machine verified it: `active` and `removed` pubs only. */
function seedDevLog(root: string, active: string[], removed: string[]): void {
  mkdirSync(join(root, 'data', 'e2e'), { recursive: true })
  const member = (pub: string) => ({ pub, kind: 'machine', machineId: 'm_seeded', label: 'box', addedAt: Date.now() - 86_400_000, seq: 1 })
  writeFileSync(join(root, 'data', 'e2e', 'devlog.json'), JSON.stringify({
    state: { acct: 'acct', head: { seq: 1, hash: 'h' }, hashes: ['h'], active: Object.fromEntries(active.map((p) => [p, member(p)])), removed },
    recent: [], frozen: null, notifiedUpTo: 1,
  }))
}

describe.skipIf(process.platform === 'win32')('harness status connection settings', () => {
  function statusRoot(): string {
    // macOS limits Unix socket paths to 104 bytes; its usual TMPDIR is already long.
    const root = mkdtempSync('/tmp/hstat-')
    dirs.push(root)
    return root
  }
  it.each([true, false])('reports the running daemon environment when caller signed in is %s', async callerSignedIn => {
    const root = statusRoot()
    if (callerSignedIn) seedSession(root)
    const data = join(root, 'data')
    mkdirSync(data)
    writeFileSync(join(data, 'adapter.pid'), String(process.pid))
    const socket = await listenLocalSocket((_req, res) => res.end(JSON.stringify({
      version: '0.3.40-dev.fixture', connected: true, signedIn: true, sessions: [],
      backendUrl: 'wss://daemon.example', autonomousEnv: 'stag', dataDir: '/daemon/state', authDir: '/daemon/auth',
    })), localSocketPath(data, Number(process.env.PORT ?? 18473))!)
    try {
      const result = await runAsync(root, ['status'], 'wss://caller.example')
      expect(result.status, result.stderr).toBe(0)
      expect(result.stdout).toContain('wss://daemon.example')
      expect(result.stdout).toMatch(/account\s+stag/)
      expect(result.stdout).toContain('running · backend connected')
      expect(result.stdout).toContain('/daemon/state')
      expect(result.stdout).toContain('/daemon/auth')
      expect(result.stdout).not.toContain('caller.example')
    } finally { await socket.close() }
  })

  it('works with an older daemon without guessing its missing account environment', async () => {
    const root = statusRoot()
    seedSession(root)
    const data = join(root, 'data')
    mkdirSync(data)
    writeFileSync(join(data, 'adapter.pid'), String(process.pid))
    const socket = await listenLocalSocket((_req, res) => res.end(JSON.stringify({
      version: '0.3.40', connected: true, sessions: [], backendUrl: 'wss://older.example',
    })), localSocketPath(data, Number(process.env.PORT ?? 18473))!)
    try {
      const result = await runAsync(root, ['status'], 'wss://caller.example')
      expect(result.status, result.stderr).toBe(0)
      expect(result.stdout).toContain('local only')
      expect(result.stdout).toMatch(/account\s+unknown/)
      expect(result.stdout).not.toContain('caller.example')
    } finally { await socket.close() }
  })
})

describe('harness status — device row', () => {
  const deviceLine = (stdout: string): string | undefined => stdout.split('\n').find((l) => /^\s+device\s/.test(l))

  it('ignores a previous account session and device list', () => {
    const root = tempRoot()
    seedSession(root)
    const { pub } = seedIdentity(root)
    seedDevLog(root, [pub], [])
    const result = runSync(root, ['status'])
    expect(result.status).toBe(0)
    expect(result.stdout).toContain('local only')
    expect(deviceLine(result.stdout)).toBeUndefined()
  })

  it('says removed with only a retired key on disk, and makes no new one', () => {
    const root = tempRoot()
    seedSession(root)
    mkdirSync(join(root, 'data', 'e2e'), { recursive: true })
    writeFileSync(join(root, 'data', 'e2e', 'identity.json.removed-1'), '{}')
    expect(deviceLine(runSync(root, ['status']).stdout)).toBe('   device     (removed — run harness login)')
    expect(existsSync(identityFile(root))).toBe(false)
  })

  it('prints no device row with no key at all, and makes no new one', () => {
    const root = tempRoot()
    seedSession(root)
    const result = runSync(root, ['status'])
    expect(result.status).toBe(0)
    expect(result.stdout).toContain('○ stopped')
    expect(deviceLine(result.stdout)).toBeUndefined()
    expect(existsSync(identityFile(root))).toBe(false)
  })

  it('says removed after being removed from the account, which also signed this machine out', () => {
    // The daemon spends the key (identity.json → .removed-*) and clears the session in one go.
    const root = tempRoot()
    mkdirSync(join(root, 'data', 'e2e'), { recursive: true })
    writeFileSync(join(root, 'data', 'e2e', 'identity.json.removed-1'), '{}')
    const result = runSync(root, ['status'])
    expect(result.status).toBe(0)
    expect(deviceLine(result.stdout)).toBe('   device     (removed — run harness login)')
    expect(existsSync(identityFile(root))).toBe(false)
  })

  it('says nothing about the account once signed out, even if the last account\'s log is still on disk', () => {
    // logout leaves devlog.json behind; reading it as "in your account" would be false.
    const root = tempRoot()
    const { pub } = seedIdentity(root)
    seedDevLog(root, [pub], [])
    const result = runSync(root, ['status'])
    expect(result.status).toBe(0)
    expect(deviceLine(result.stdout)).toBeUndefined()
  })
})
