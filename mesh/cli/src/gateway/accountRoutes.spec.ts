import { describe, expect, it, vi } from 'vitest'
import type { HttpAnswer } from '../core/api.js'
import { accountRoutes, gatewayHttp, type AccountBackend } from './accountRoutes.js'

/** A backend that says what it was handed. */
const echo = (): AccountBackend & ReturnType<typeof vi.fn> => vi.fn(async (method: string, path: string, body?: unknown): Promise<HttpAnswer> =>
  ({ status: 200, body: { method, path, ...(body === undefined ? {} : { body }) } }))
const INVALID_JSON = { status: 400, body: { error: { code: 'BAD_REQUEST', message: 'Invalid JSON body' } } }
const NOT_FOUND = { status: 404, body: { error: 'not found' } }

describe('the account\'s routes, answered by the gateway', () => {
  it('forwards the reads as they are', async () => {
    const backend = echo()
    const routes = accountRoutes(backend)
    for (const path of ['/api/desk', '/api/agent-messages']) {
      expect(await routes('GET', `${path}?ignored=1`)).toEqual({ status: 200, body: { method: 'GET', path } })
    }
  })

  it('does not forward account, handoff, or approval requests', async () => {
    const backend = echo()
    for (const path of ['/api/auth/me', '/api/auth/qr/approve', '/api/auth/handoff', '/api/auth/box/ticket']) {
      expect((await accountRoutes(backend)('POST', path, '{}', true)).status).toBe(404)
    }
    expect(backend).not.toHaveBeenCalled()
  })

  it('forwards the desk\'s ops, a tab\'s switch and the account\'s name with their bodies, and says a body that is no JSON in their words', async () => {
    const routes = accountRoutes(echo())
    expect(await routes('POST', '/api/desk/ops', '{"ops":[]}')).toEqual({ status: 200, body: { method: 'POST', path: '/api/desk/ops', body: { ops: [] } } })
    expect(await routes('POST', '/api/desk/ops', 'null')).toEqual({ status: 200, body: { method: 'POST', path: '/api/desk/ops', body: null } })
    expect(await routes('PATCH', '/api/agent-messages/tabs/app_1-x', '{"enabled":true}'))
      .toEqual({ status: 200, body: { method: 'PATCH', path: '/api/agent-messages/tabs/app_1-x', body: { enabled: true } } })
    for (const [method, path] of [['POST', '/api/desk/ops'], ['PATCH', '/api/agent-messages/tabs/app']]) {
      expect(await routes(method, path, '{nope'), path).toEqual(INVALID_JSON)
    }
    for (const [method, path] of [['PATCH', '/api/agent-messages/tabs/bad.tab'], ['GET', '/api/desk/ops'], ['POST', '/api/auth/qr/claim'], ['GET', '/api/product-usage/report'], ['GET', '/api/machines/m1'], ['GET', '/api/nowhere']]) {
      expect(await routes(method, path, '{}'), `${method} ${path}`).toEqual(NOT_FOUND)
    }
  })

  it('has no product report, feedback or preference endpoint', async () => {
    const backend = echo()
    for (const path of ['report', 'feedback', 'settings']) {
      for (const method of ['GET', 'POST']) {
        expect(await accountRoutes(backend)(method, '/api/product-usage/' + path, '{}', true)).toEqual(NOT_FOUND)
      }
    }
    expect(backend).not.toHaveBeenCalled()
  })

  it('renames and deletes a machine by its id, decoded and encoded again, the name and nothing else forwarded', async () => {
    const log = vi.fn()
    const routes = accountRoutes(echo(), log)
    expect(await routes('PATCH', '/api/machines/m%201?x=1', '{"name":"Studio","extra":1}'))
      .toEqual({ status: 200, body: { method: 'PATCH', path: '/api/machines/m%201', body: { name: 'Studio' } } })
    expect(await routes('DELETE', '/api/machines/m%2F1')).toEqual({ status: 200, body: { method: 'DELETE', path: '/api/machines/m%2F1' } })
    expect(await routes('PATCH', '/api/machines/', '{"name":"Studio"}')).toEqual({ status: 400, body: { error: 'MISSING_MACHINE_ID' } })
    expect(await routes('DELETE', '/api/machines/')).toEqual({ status: 400, body: { error: 'MISSING_MACHINE_ID' } })
    expect(await routes('PATCH', '/api/machines/m1', '{}')).toEqual({ status: 400, body: { error: 'MISSING_NAME' } })
    expect(await routes('PATCH', '/api/machines/m1', 'nope')).toEqual({ status: 400, body: { error: 'bad json' } })
    // What threw in the door's own code is the 500 its catch-all answered, said in the log.
    expect(await routes('PATCH', '/api/machines/m1', 'null')).toEqual({ status: 500, body: { error: 'INTERNAL' } })
    expect(await routes('PATCH', '/api/machines/%E0%A4%A', '{"name":"Studio"}')).toEqual({ status: 500, body: { error: 'INTERNAL' } })
    expect(log).toHaveBeenLastCalledWith('[gateway] PATCH failed: URIError')
  })

  it('does not read ratings or publish reviews', async () => {
    const backend = echo()
    for (const method of ['GET', 'PUT', 'DELETE']) {
      expect(await accountRoutes(backend)(method, '/api/store/ratings')).toEqual(NOT_FOUND)
    }
    expect(backend).not.toHaveBeenCalled()
  })

  it('answers a backend body that is no record as `{}`, as the door wrote it from the gateway\'s process', async () => {
    for (const body of [null, ['PRIVATE'], 'PRIVATE']) {
      const routes = accountRoutes(async () => ({ status: 200, body: body as never }))
      expect(await routes('GET', '/api/desk')).toEqual({ status: 200, body: {} })
    }
  })

  it('answers a backend call that throws as the door\'s proxy did, said in the log', async () => {
    const log = vi.fn()
    const routes = accountRoutes(async () => { throw new TypeError('fetch failed') }, log)
    expect(await routes('GET', '/api/desk')).toEqual({ status: 502, body: { success: false, error: { code: 'PROXY_FAILED', message: 'fetch failed' } } })
    expect(log).toHaveBeenCalledWith('[gateway] GET failed: TypeError')
    const odd = accountRoutes(async () => { throw 'odd' as unknown as Error }, log)
    expect(await odd('GET', '/api/desk')).toEqual({ status: 502, body: { success: false, error: { code: 'PROXY_FAILED', message: 'INTERNAL' } } })
    expect(log).toHaveBeenLastCalledWith('[gateway] GET failed: string')
    const silent = vi.spyOn(console, 'error').mockImplementation(() => {})
    expect(await accountRoutes(echo())('PATCH', '/api/machines/%E0', '{}')).toEqual({ status: 500, body: { error: 'INTERNAL' } })
    expect(silent).toHaveBeenCalledWith('[gateway] PATCH failed: URIError')
    silent.mockRestore()
  })
})

describe('the gateway\'s one request for its routes of the door', () => {
  const device = vi.fn(async () => ({ status: 200, body: { device: true } }))
  const account = vi.fn(async (method: string, target: string, text?: string, socket?: boolean): Promise<HttpAnswer> => ({ status: 200, body: { method, target, ...(text === undefined ? {} : { text }), ...(socket ? { socket } : {}) } }))
  const keys = vi.fn((method: string, path: string, text?: string): Promise<HttpAnswer> | null => (path === '/api/pairs' ? Promise.resolve({ status: 200, body: { keys: true, method, path, ...(text === undefined ? {} : { text }) } }) : null))
  const http = gatewayHttp(device, keys, account)
  const owner = { local: true, owner: true }

  it('hands the Wi-Fi device\'s routes to their own handler, whoever asks: it checks them itself', async () => {
    const closed = new AbortController().signal
    const payload = { method: 'GET', target: '/api/autonomous-device/list' }
    expect(await http(payload, { local: false, owner: true }, closed)).toEqual({ status: 200, body: { device: true } })
    expect(device).toHaveBeenCalledWith(payload, { local: false, owner: true }, closed)
  })

  it('answers the account\'s only for this computer\'s owner on this computer, with the method, target and body as sent', async () => {
    expect(await http({ method: 'POST', target: '/api/desk/ops', body: '{}' }, owner)).toEqual({ status: 200, body: { method: 'POST', target: '/api/desk/ops', text: '{}' } })
    expect(await http({ method: 5, target: 7, body: {} }, owner)).toEqual({ status: 200, body: { method: '', target: '' } })
    for (const asker of [{ local: false, owner: true }, { local: true, owner: false }, { local: true, owner: true, guest: 'kim@acme.io' }]) {
      expect(await http({ method: 'GET', target: '/api/desk' }, asker), JSON.stringify(asker)).toEqual({ status: 403, body: { error: 'FORBIDDEN' } })
    }
    expect(account).toHaveBeenCalledTimes(2)
  })

  it('hands the keys\' routes to their own handler, with the path its query left out, and the rest to the account\'s', async () => {
    keys.mockClear()
    expect(await http({ method: 'GET', target: '/api/pairs?all=1' }, owner)).toEqual({ status: 200, body: { keys: true, method: 'GET', path: '/api/pairs' } })
    expect(await http({ method: 'GET', target: '/api/pairs', body: 'x' }, { local: true, owner: false })).toEqual({ status: 403, body: { error: 'FORBIDDEN' } })
    expect(keys).toHaveBeenCalledTimes(1)
  })

  it('tells the account\'s routes whether the door over the daemon\'s own socket asked, and never a remote one', async () => {
    expect(await http({ method: 'POST', target: '/api/auth/handoff?x=1', body: '' }, { ...owner, door: 'socket' })).toEqual({ status: 200, body: { method: 'POST', target: '/api/auth/handoff?x=1', text: '', socket: true } })
    expect(await http({ method: 'POST', target: '/api/auth/handoff', body: '' }, { ...owner, connection: 'local:w1' })).toEqual({ status: 200, body: { method: 'POST', target: '/api/auth/handoff', text: '' } })
    expect(await http({ method: 'POST', target: '/api/auth/handoff', body: '' }, { local: false, owner: true, door: 'socket' })).toEqual({ status: 403, body: { error: 'FORBIDDEN' } })
  })
})
