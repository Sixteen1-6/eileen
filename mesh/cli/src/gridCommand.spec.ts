/**
 * The `grid` seam — the real CLI as a subprocess, against a fake backend and a fake `grid`.
 *
 * The fake `grid` is first on PATH and records the argv and the standard input it was handed. It
 * **refuses** a `login` argv without `--harness`: asserting that the harness asked for the hand-off
 * is the one thing a fake binary can honestly check, since it cannot exchange a token the way the
 * real CLI does.
 *
 * Three commands meet here, and the last two are about what does NOT happen: `harness grid login`
 * hands a token over, `harness grid logout` passes straight through to `grid logout` without
 * reproducing any of it, and `harness logout` mentions the grid credential store without touching it.
 */
import { spawn } from 'child_process'
import { createServer, type Server } from 'http'
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'fs'
import { tmpdir } from 'os'
import { delimiter, join } from 'path'
import { fileURLToPath } from 'url'
import { afterEach, describe, expect, it } from 'vitest'
import { useBundledCli } from './__fixtures__/bundledCli.js'
import { SIGN_OUT_BUTTON_FLAG } from './lib/signOut.js'

const CLI_ROOT = fileURLToPath(new URL('..', import.meta.url))
const cli = useBundledCli()
const dirs: string[] = []
const servers: Server[] = []

afterEach(async () => {
  for (const dir of dirs.splice(0)) rmSync(dir, { recursive: true, force: true })
  for (const server of servers.splice(0)) {
    server.closeAllConnections?.()
    await new Promise<void>((resolve) => server.close(() => resolve()))
  }
})

/** Records what it was given, then behaves as the surrounding test's env vars tell it to.
 *  Extensionless, so Node runs it as CommonJS regardless of any package.json above it. */
const FAKE_GRID = `#!/usr/bin/env node
'use strict'
const { writeFileSync } = require('fs')
const args = process.argv.slice(2)

function answer(stdin) {
  writeFileSync(process.env.FAKE_GRID_RECORD, JSON.stringify({ args, stdin, env: process.env }))
  // The guard is scoped to the verb it belongs to. Only the LOGIN hand-off must ask for
  // \`--harness\`; \`grid logout\` has no such flag, and refusing it here would make the passthrough
  // untestable against the same fake.
  if (args[0] === 'login' && !args.includes('--harness')) {
    process.stderr.write('fake grid: refusing argv that does not ask for the hand-off\\n')
    process.exitCode = 64
    return
  }
  if (process.env.FAKE_GRID_STDOUT) process.stdout.write(process.env.FAKE_GRID_STDOUT)
  // The refusal envelope the real \`grid\` writes under \`--json\` only (\`cli/json_error.py\`), one
  // line, BEFORE the interpreter prints the same sentence in plain text on its way out.
  if (process.env.FAKE_GRID_ENVELOPE && args.includes('--json')) {
    process.stderr.write(JSON.stringify({ error: { code: null, message: process.env.FAKE_GRID_ENVELOPE, status: 409 } }) + '\\n')
  }
  // Where the real \`grid\` puts every refusal — see the test that reads it back off the result line.
  if (process.env.FAKE_GRID_STDERR) process.stderr.write(process.env.FAKE_GRID_STDERR)
  process.exitCode = Number(process.env.FAKE_GRID_EXIT || '0')
}

// Standard input is read on the hand-off and NOWHERE else. The logout passthrough inherits stdin
// from the harness, whose own caller may never close it — so a fake that waited for end-of-file on
// every argv would hang the pair instead of measuring it.
if (args[0] === 'login') {
  let stdin = ''
  process.stdin.setEncoding('utf8')
  process.stdin.on('data', (chunk) => { stdin += chunk })
  process.stdin.on('end', () => answer(stdin))
} else {
  answer('')
}
`

function tempRoot(): string {
  const root = mkdtempSync(join(tmpdir(), 'harness-cli-grid-'))
  dirs.push(root)
  return root
}

type GridOnPath = 'runnable' | 'absent' | 'not-executable'

/** A `grid` on PATH, in one of the three states the hand-off has to tell apart.
 *
 *  `not-executable` is the one that earns its keep: it is the only case where the PATH pre-check and
 *  the spawn disagree — the check refuses it as unrunnable, while a spawn would answer EACCES, which
 *  is NOT the ENOENT the fallback recognises. Without it, deleting the pre-check entirely leaves the
 *  absent case green, and the test named for it would be measuring nothing of its own. */
function fakeGridBin(root: string, state: GridOnPath): string {
  const dir = join(root, 'bin')
  mkdirSync(dir, { recursive: true })
  if (state === 'absent') return dir
  const script = join(dir, 'grid')
  writeFileSync(script, FAKE_GRID)
  chmodSync(script, state === 'runnable' ? 0o755 : 0o644)
  return dir
}

/** The same fake, somewhere PATH does not reach, for the case where the harness is TOLD where
 *  `grid` is. Its shebang names this process's Node by absolute path, because that case runs with
 *  an empty PATH — where `#!/usr/bin/env node` would fail for a reason that is not the one under
 *  test. */
function fakeGridOutsidePath(root: string): string {
  const dir = join(root, 'elsewhere')
  mkdirSync(dir, { recursive: true })
  const script = join(dir, 'grid')
  writeFileSync(script, FAKE_GRID.replace('#!/usr/bin/env node', `#!${process.execPath}`))
  chmodSync(script, 0o755)
  return script
}

function recordFile(root: string): string { return join(root, 'grid-invocation.json') }

function readRecord(root: string): { args: string[]; stdin: string; env: Record<string, string> } {
  return JSON.parse(readFileSync(recordFile(root), 'utf8'))
}

function seedSession(root: string, overrides: Record<string, unknown> = {}): void {
  const authDir = join(root, 'auth')
  mkdirSync(authDir, { recursive: true })
  writeFileSync(join(authDir, 'session.json'), JSON.stringify({
    version: 1,
    accessToken: 'tok_seeded',
    refreshToken: 'refresh_seeded',
    expiresAt: Date.now() + 60 * 60_000, // an hour out — accessToken() must not attempt a refresh
    autonomousEnv: 'prod',
    computerId: 'a'.repeat(32),
    machineId: 'm_seeded',
    updatedAt: Date.now(),
    ...overrides,
  }))
}

function envFor(root: string, backendUrl?: string, extra: NodeJS.ProcessEnv = {}, grid: GridOnPath = 'runnable'): NodeJS.ProcessEnv {
  // The harness resolves `grid` as HARNESS_GRID_BIN → the managed runtime → PATH (lib/gridExec.ts).
  // The fake below is put on PATH, so the two answers that would outrank it are taken away: a
  // developer's own override never reaches the child, and the runtime dir is one with no
  // `current-grid` in it — not this machine's `~/.harness/runtime`.
  const { HARNESS_GRID_BIN: _developersOwn, ...inherited } = process.env
  return {
    ...inherited,
    HOME: root,
    USERPROFILE: root, // Windows' HOME: the resolver's last stop is `%USERPROFILE%\.local\bin`
    HARNESS_AUTH_DIR: join(root, 'auth'),
    ADAPTER_DATA_DIR: join(root, 'data'),
    ADAPTER_CLI_DIR: join(root, 'cli'),
    ADAPTER_RUNTIME_DIR: join(root, 'runtime'),
    ADAPTER_COMPUTER_ID_FILE: join(root, 'computer-id'),
    ADAPTER_UPDATE_DISABLE: 'true',
    // The fake goes FIRST so it wins over any real `grid` this machine has. Unless it is meant to be
    // unusable — then the rest of PATH is dropped entirely, or a developer's own installed `grid`
    // answers and the test measures their machine instead of the refusal (it did: a real CLI
    // predating `--harness` exited 2, which read as an outdated CLI rather than an absent one).
    PATH: grid === 'runnable'
      ? `${fakeGridBin(root, grid)}${delimiter}${process.env.PATH ?? ''}`
      : fakeGridBin(root, grid),
    FAKE_GRID_RECORD: recordFile(root),
    ...(backendUrl ? { BACKEND_WS_URL: backendUrl.replace(/^http/, 'ws') } : {}),
    ...extra,
  }
}

type Run = { status: number | null; stdout: string; stderr: string }

/** Async spawn — REQUIRED whenever the child talks to a fake backend hosted in THIS process, which
 *  spawnSync would block the event loop of until the child exits, deadlocking both.
 *
 *  ⚠️ Resolves on **`close`**, never `exit`. `exit` fires while the child's stdio may still hold
 *  unemitted data, so a terminating NDJSON line written just before the process ends can be missing
 *  from `stdout` — and the cases below compare it for EQUALITY. A regression that DROPPED that line
 *  would produce the same shorter stdout, so the flake would make the real failure look like noise. */
function run(root: string, args: string[], backendUrl?: string, extra: NodeJS.ProcessEnv = {}, grid: GridOnPath = 'runnable'): Promise<Run> {
  return new Promise((resolve) => {
    const child = spawn(process.execPath, [cli(), ...args], {
      cwd: CLI_ROOT,
      env: envFor(root, backendUrl, extra, grid),
    })
    let stdout = ''
    let stderr = ''
    child.stdout.on('data', (c: Buffer) => { stdout += c.toString() })
    child.stderr.on('data', (c: Buffer) => { stderr += c.toString() })
    child.once('close', (status) => resolve({ status, stdout, stderr }))
  })
}

function ndjson(stdout: string): Record<string, unknown>[] {
  return stdout.trim().split('\n').filter(Boolean).map((line) => JSON.parse(line))
}

/** The `/api/auth/*` + resolve-computer calls the harness sign-in makes — real network shape. */
function fakeBackend(handlers: {
  authorizeNative?: (body: any) => any
  exchange?: (body: any) => any
  resolveComputer?: (body: any) => any
  refresh?: (body: any) => { status: number; body: unknown }
  /** `POST /api/grid/name` — the account's minted grid name. Absent = an older backend, which is
   *  what every case that does not stub it is exercising (the route 404s and grid setup is skipped). */
  gridName?: (body: any) => any
}): Promise<{ server: Server; base: string }> {
  return new Promise((resolve) => {
    const server = createServer((req, res) => {
      let raw = ''
      req.on('data', (c) => { raw += c })
      req.on('end', () => {
        const body = raw ? JSON.parse(raw) : {}
        const send = (data: unknown): void => {
          res.writeHead(200, { 'content-type': 'application/json' })
          res.end(JSON.stringify({ success: true, data }))
        }
        if (req.url === '/api/auth/authorize-native' && handlers.authorizeNative) { send(handlers.authorizeNative(body)); return }
        if (req.url === '/api/auth/exchange' && handlers.exchange) { send(handlers.exchange(body)); return }
        if (req.url === '/api/machines/resolve-computer' && handlers.resolveComputer) { send(handlers.resolveComputer(body)); return }
        if (req.url === '/api/grid/name' && handlers.gridName) { send(handlers.gridName(body)); return }
        if (req.url === '/api/auth/refresh' && handlers.refresh) {
          const answer = handlers.refresh(body)
          res.writeHead(answer.status, { 'content-type': 'application/json' })
          res.end(JSON.stringify(answer.body))
          return
        }
        res.writeHead(404, { 'content-type': 'application/json' })
        res.end(JSON.stringify({ success: false, error: { message: 'not stubbed' } }))
      })
    })
    servers.push(server)
    server.listen(0, '127.0.0.1', () => {
      const address = server.address()
      const port = typeof address === 'object' && address ? address.port : 0
      resolve({ server, base: `http://127.0.0.1:${port}` })
    })
  })
}

const signedInBackend = () => fakeBackend({ resolveComputer: () => ({ machine: { machineId: 'm_seeded' } }) })

describe('the fake grid itself', () => {
  /** The positive row for the fake's own guard.
   *
   *  Every case below asserts the argv the harness sent, and the fake refusing argv that omits
   *  `--harness` is what makes those assertions mean "the hand-off was asked for" rather than
   *  "some argv arrived". But the harness ALWAYS sends the flag, so nothing in this file ever
   *  drives that branch — a fake whose refusal had rotted away would look exactly like one that
   *  works, and the suite would go on reporting the seam as covered. So drive it directly. */
  it('refuses argv that does not ask for the hand-off', async () => {
    const root = tempRoot()
    const grid = join(fakeGridBin(root, 'runnable'), 'grid')

    const refused = await new Promise<number | null>((resolve) => {
      const child = spawn(process.execPath, [grid, 'login', '--json'], {
        env: { ...process.env, FAKE_GRID_RECORD: recordFile(root) },
      })
      child.stdin.end('a-token\n')
      child.once('close', resolve)
    })

    expect(refused).toBe(64)
    // And it still records what it was given, so a refusal is diagnosable rather than silent.
    expect(readRecord(root).args).toEqual(['login', '--json'])
  }, 20_000)
})

describe('the harness grid namespace', () => {
  it('refuses a subcommand it does not have', async () => {
    const root = tempRoot()
    seedSession(root)

    const result = await run(root, ['grid', 'nonsense'], 'http://127.0.0.1:1')

    expect(result.status).toBe(1)
    expect(result.stderr).toContain('Unknown command: grid nonsense')
  }, 20_000)
})

// ── signing out ────────────────────────────────────────────────────────────────────────────────
//
// Two verbs, and the tests below are mostly about the wall between them: `harness grid logout` runs
// the grid sign-out and nothing of the harness's, and `harness logout` mentions the grid credential
// store without reading a byte of it or deleting it.

/** The grid credential store, as `grid` itself lays it out: `<GRID_HOME>/credentials.toml`. */
function seedGridCredentials(dir: string): string {
  mkdirSync(dir, { recursive: true })
  const file = join(dir, 'credentials.toml')
  writeFileSync(file, 'session_token = "grid_seeded"\n')
  return file
}

/** `harness logout`, with GRID_HOME under this test's control rather than the developer's shell.
 *
 *  A stray `GRID_HOME` in the ambient environment would point the check at a directory this test
 *  never wrote, and the SILENT case would then pass for entirely the wrong reason. Passing
 *  `undefined` drops the variable from the child's environment altogether, which is the state the
 *  `~/.grid` default is for. */
function runLogout(root: string, gridHome?: string, grid: GridOnPath = 'runnable'): Promise<Run> {
  // As the desktop app's Sign out runs it: with no terminal, a sign-out needs the button's flag (lib/signOut.ts).
  return run(root, ['logout', SIGN_OUT_BUTTON_FLAG], 'http://127.0.0.1:1', { GRID_HOME: gridHome }, grid)
}

describe('harness grid logout', () => {
  it('runs the grid sign-out and answers with the child\'s own exit code', async () => {
    const root = tempRoot()
    seedSession(root)

    // Port 1 for the backend: nothing on this path may reach it. The grid sign-out is the grid's
    // business, and a harness session this command never reads is one it can never be blocked by.
    const result = await run(root, ['grid', 'logout'], 'http://127.0.0.1:1',
      { FAKE_GRID_STDOUT: 'Signed out. Removed credentials for 2 grids.\n' })

    expect(result.status).toBe(0)
    expect(result.stdout).toContain('Removed credentials for 2 grids.')
    expect(readRecord(root).args).toEqual(['logout'])
  }, 20_000)

  it('carries a refusal out as a non-zero exit, in the child\'s own words', async () => {
    const root = tempRoot()
    seedSession(root)
    // The shape `grid logout` refuses in: it will not delete credentials it may still need to
    // deregister a serve child with, and it says so on stderr.
    const refusal = 'dt-edge: still serving on pid 4242. Stop it, or sign out with --force.\n'

    const result = await run(root, ['grid', 'logout'], 'http://127.0.0.1:1',
      { FAKE_GRID_EXIT: '1', FAKE_GRID_STDERR: refusal })

    expect(result.status).toBe(1)
    expect(result.stderr).toContain('still serving on pid 4242')
  }, 20_000)

  it('lets --force reach the child, so the override a person already knows still works', async () => {
    const root = tempRoot()
    seedSession(root)

    const result = await run(root, ['grid', 'logout', '--force'], 'http://127.0.0.1:1')

    expect(result.status).toBe(0)
    expect(readRecord(root).args).toEqual(['logout', '--force'])
  }, 20_000)

  it('passes --json through and hands back the child\'s answer unwrapped', async () => {
    const root = tempRoot()
    seedSession(root)

    const result = await run(root, ['grid', 'logout', '--json'], 'http://127.0.0.1:1',
      { FAKE_GRID_STDOUT: '{"signed_out":true,"grids":2}\n' })

    expect(result.status).toBe(0)
    expect(readRecord(root).args).toEqual(['logout', '--json'])
    // ⚠️ EXACTLY the child's document, with no harness envelope around it and no result line after
    // it. `harness grid login --json` has two halves to reconcile and therefore emits its own
    // terminating line; this command has ONE, so anything it added would be a second dialect of an
    // answer `grid logout` already gives.
    expect(result.stdout.trim()).toBe('{"signed_out":true,"grids":2}')
  }, 20_000)

  it('never signs the harness out, not even when the grid sign-out refuses', async () => {
    const root = tempRoot()
    seedSession(root)
    const session = join(root, 'auth', 'session.json')
    const before = readFileSync(session, 'utf8')

    const result = await run(root, ['grid', 'logout'], 'http://127.0.0.1:1', { FAKE_GRID_EXIT: '1' })

    expect(result.status).toBe(1)
    // No cascade in this direction either: a grid condition decides the exit code and nothing else.
    expect(existsSync(session)).toBe(true)
    expect(readFileSync(session, 'utf8')).toBe(before)
  }, 20_000)

  it('says there is no grid CLI rather than crashing on the spawn', async () => {
    const root = tempRoot()
    seedSession(root)

    const result = await run(root, ['grid', 'logout'], 'http://127.0.0.1:1', {}, 'absent')

    expect(result.status).toBe(1)
    // Named as the missing thing it is. `toContain('grid')` would be satisfied by the dispatcher's
    // own "Unknown command: grid logout", which is what this said before the command existed.
    expect(result.stderr).toContain('PATH')
    expect(result.stderr).not.toContain('Unknown command')
    expect(result.stderr).not.toContain('Failed to start adapter')
  }, 20_000)

  it('drops only the verb it consumed, never a later token that spells it', async () => {
    const root = tempRoot()
    seedSession(root)

    // `grid logout` takes no option value TODAY, so this is the passthrough's stated contract rather
    // than a flag that exists: "a flag `grid logout` grows tomorrow works here the day it ships".
    // Filtering the argv by VALUE would forward `--reason` with its value eaten.
    const result = await run(root, ['grid', 'logout', '--reason', 'logout'], 'http://127.0.0.1:1')

    expect(result.status).toBe(0)
    expect(readRecord(root).args).toEqual(['logout', '--reason', 'logout'])
  }, 20_000)

  it('reports a grid it cannot RUN as missing too', async () => {
    const root = tempRoot()
    seedSession(root)

    const result = await run(root, ['grid', 'logout'], 'http://127.0.0.1:1', {}, 'not-executable')

    // This module keeps its OWN copy of the PATH pre-check, so the sibling case in the hand-off
    // suite proves nothing about it. The case above would survive that pre-check being deleted here
    // — an empty PATH answers ENOENT, which the spawn's own fallback maps to the same sentence. A
    // present-but-unrunnable file answers EACCES, which it does not.
    expect(result.status).toBe(1)
    expect(result.stderr).toContain('PATH')
  }, 20_000)
})

describe('harness grid env', () => {
  it('prints the grid\'s exports from the harness\'s own grid, for a shell to eval', async () => {
    const root = tempRoot()
    seedSession(root)
    const exports = "export OPENAI_BASE_URL='https://relay.example/g/1/relay/v1'\nexport OPENAI_API_KEY='k'\n"

    const result = await run(root, ['grid', 'env', 'team grid'], 'http://127.0.0.1:1', { FAKE_GRID_STDOUT: exports })

    expect(result.status).toBe(0)
    expect(result.stdout).toBe(exports)
    expect(readRecord(root).args).toEqual(['--remote', 'info', 'team grid', '--env'])
  }, 20_000)

  it('carries the grid\'s refusal out in its own words and exit code', async () => {
    const root = tempRoot()
    seedSession(root)

    const result = await run(root, ['grid', 'env', 'home'], 'http://127.0.0.1:1',
      { FAKE_GRID_EXIT: '1', FAKE_GRID_STDERR: 'Unknown grid home.\n' })

    expect(result.status).toBe(1)
    expect(result.stderr).toContain('Unknown grid home.')
    expect(result.stdout).toBe('')
  }, 20_000)

  it('asks for a grid, and never passes a flag to grid as one', async () => {
    const root = tempRoot()
    seedSession(root)

    for (const args of [['grid', 'env'], ['grid', 'env', '--help']]) {
      const result = await run(root, args, 'http://127.0.0.1:1')
      expect(result.status).toBe(2)
      expect(result.stderr).toContain('Usage: harness grid env <grid>')
    }
  }, 20_000)
})
