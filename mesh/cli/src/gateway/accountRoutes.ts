/** Routes still available through the local gateway. */
import type { HttpAnswer, ServiceRequest } from '../core/api.js'
import { errorKind } from '../lib/log.js'
import type { keyRoutes } from './keyRoutes.js'

/** A call of the account's backend, as the gateway makes it (gateway/start.ts `ops.backend`). */
export type AccountBackend = (method: string, path: string, body?: unknown) => Promise<HttpAnswer>

const TAB = /^\/api\/agent-messages\/tabs\/([A-Za-z0-9_-]{1,64})$/

const answer = (status: number, body: Record<string, unknown>): HttpAnswer => ({ status, body })
const NOT_FOUND = answer(404, { error: 'not found' })
const BAD_JSON = answer(400, { error: 'bad json' })
const INVALID_JSON = answer(400, { error: { code: 'BAD_REQUEST', message: 'Invalid JSON body' } })

/** What a route does: answer now, or call the backend. */
type Route = HttpAnswer | (() => Promise<HttpAnswer>)

/** The body read as JSON, or none. */
const parsed = (text: string | undefined): { value: unknown } | null => {
  try { return { value: JSON.parse(text ?? '') } } catch { return null }
}

/** A backend's answer as the door wrote it from the gateway's process: a body that is no record (`null`, a list) as `{}`. */
const recorded = (result: HttpAnswer): HttpAnswer =>
  (result.body && typeof result.body === 'object' && !Array.isArray(result.body) ? result : { ...result, body: {} })

function routeOf(backend: AccountBackend, method: string, target: string, text: string | undefined, socket: boolean): Route {
  const path = target.split('?')[0]
  const forward = (to: string, body?: unknown): Route => async () => recorded(await backend(method, to, body))
  /** The body as JSON, then what [then] makes of it; [bad] when it is not JSON, in the route's own words. */
  const json = (bad: HttpAnswer, then: (value: unknown) => Route): Route => {
    const read = parsed(text)
    return read ? then(read.value) : bad
  }
  if (method === 'GET' && (path === '/api/desk' || path === '/api/agent-messages')) return forward(path)
  // The window's tab edits (backend routes/desk.ts), which it hears everyone else's as `desk_changed`, and the account's
  // name (`{ name }`, task #2654), which the backend checks and answers as GET does.
  if ((method === 'POST' && path === '/api/desk/ops')) return json(INVALID_JSON, (value) => forward(path, value))
  // An older window's tab switch for Agent Messages, passed on so it gets the answer it expects: the account's experiment
  // decides, so it wakes nothing.
  const tab = method === 'PATCH' ? TAB.exec(path) : null
  if (tab) return json(INVALID_JSON, (value) => forward(`/api/agent-messages/tabs/${tab[1]}`, value))
  // A machine's rename and delete. A machine id that does not decode, or a rename's body of `null`, throws here as it did
  // in the door, and is answered as it was there (`accountRoutes`).
  if ((method === 'PATCH' || method === 'DELETE') && path.startsWith('/api/machines/')) {
    const machineId = decodeURIComponent(path.slice('/api/machines/'.length))
    if (!machineId) return answer(400, { error: 'MISSING_MACHINE_ID' })
    const to = `/api/machines/${encodeURIComponent(machineId)}`
    if (method === 'DELETE') return forward(to)
    return json(BAD_JSON, (value) => {
      const name = (value as { name?: unknown }).name
      return name ? forward(to, { name }) : answer(400, { error: 'MISSING_NAME' })
    })
  }
  return NOT_FOUND
}

/**
 * The account's routes, answered: [method] and [target] as the client sent them, [text] the body as the door read it.
 * Nothing is thrown: what threw in the door's own code (a machine id that does not decode) is the 500 its catch-all
 * gave, and a backend call that throws is the 502 its proxy gave, each said in this process's log.
 */
export function accountRoutes(backend: AccountBackend, log: (line: string) => void = (line) => console.error(line)) {
  return async (method: string, target: string, text?: string, socket = false): Promise<HttpAnswer> => {
    let route: Route
    try { route = routeOf(backend, method, target, text, socket) } catch (error) {
      log(`[gateway] ${method} failed: ${errorKind(error)}`)
      return answer(500, { error: 'INTERNAL' })
    }
    if (typeof route !== 'function') return route
    try { return await route() } catch (error) {
      log(`[gateway] ${method} failed: ${errorKind(error)}`)
      return answer(502, { success: false, error: { code: 'PROXY_FAILED', message: error instanceof Error ? error.message : 'INTERNAL' } })
    }
  }
}

/**
 * The gateway's one request for its routes of the door (`gateway_http`, core/api.ts `GATEWAY_REQUESTS`): the Wi-Fi
 * device's to their own handler (lib/autonomous-device/localHttp.ts), the keys' to [keys] (gateway/keyRoutes.ts), the
 * account's to [account], with whether the door over the daemon's own socket asked (`asker.door`), which the phone's
 * sign-in code needs. Only this computer's owner, on this computer: the door's caller, or a client of the local
 * WebSocket, whose door asks the same (localWsServer.ts); a remote client or a guest is refused as the door refuses a
 * write.
 */
export function gatewayHttp(device: ServiceRequest, keys: ReturnType<typeof keyRoutes>, account: ReturnType<typeof accountRoutes>): ServiceRequest {
  return async (payload, asker, closed) => {
    const target = typeof payload.target === 'string' ? payload.target : ''
    if (target.startsWith('/api/autonomous-device/')) return device(payload, asker, closed)
    if (!asker.local || !asker.owner || asker.guest !== undefined) return { status: 403, body: { error: 'FORBIDDEN' } }
    const method = typeof payload.method === 'string' ? payload.method : ''
    const body = typeof payload.body === 'string' ? payload.body : undefined
    return { ...await (keys(method, target.split('?')[0], body) ?? account(method, target, body, asker.door === 'socket')) }
  }
}
