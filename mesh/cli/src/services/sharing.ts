import { SHARE_REQUESTS, type CoreApi, type CorePorts, type ServiceRequests } from '../core/api.js'

export { SHARE_REQUESTS }

// A client from before the fork may still request an invitation. Never
// open saved grants, start a publisher, or grant an observer access.
export function startSharing(_core: CoreApi, ports: CorePorts): ServiceRequests {
  ports.sharing = { observer() {}, linkDown() {}, stop() {} }
  return Object.fromEntries(SHARE_REQUESTS.map(type => [type, () => ({ error: 'SHARING_UNAVAILABLE' })]))
}
