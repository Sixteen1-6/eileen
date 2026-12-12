import type { CoreApi, ServiceRequests } from '../core/api.js'
export { ROUTER_REQUESTS } from '../core/api.js'

/** Old clients can still ask. They must choose a session explicitly. */
export function startRouter(_core: CoreApi): ServiceRequests {
  return { route_decide: async () => ({ error: 'ROUTING_UNAVAILABLE' }) }
}
