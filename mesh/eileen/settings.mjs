// These are deployment decisions. An old Harness environment file must not
// turn downloads back on or change the relay into a control plane.
export const settings = Object.freeze({
  BACKEND_WS_URL: '',
  WEB_URL: '',
  HARNESS_STORE_CATALOG_URL: '',
  HARNESS_BILLING_ENABLED: 'false',
  ADAPTER_UPDATE_DISABLE: 'true',
  ADAPTER_UPDATE_URL: '',
  ADAPTER_RUNTIME_METADATA_URL: '',
  ADAPTER_GRID_RUNTIME_METADATA_URL: '',
  DISABLE_GRID_INSTALL: 'true',
  HARNESS_TUI_MANIFEST_URL: '',
  CABLE_DISABLE: 'true',
  CABLE_FW_DISABLE: 'true',
  CABLE_FW_MANIFEST_URL: '',
  CABLE_STT_PATH: '',
  VOICE_ROUTE_MODEL: '',
  ORI_VOICE_ROUTE_MODEL: '',
  TERMINAL_P2P_FORCE_RELAY: 'false',
})

export function companyHost(hostname) {
  const host = hostname.toLowerCase().replace(/\.+$/, '')
  return [['autonomous', 'ai'], ['autonomousdev', 'xyz'], ['deepgram', 'com']].some(parts => {
    const domain = parts.join('.')
    return host === domain || host.endsWith('.' + domain)
  }) || host.startsWith('autonomous-code-prod-shard-') || host.includes(['s3', 'autonomous', 'upgrade', '3'].join('-'))
}

export function relayUrl(value) {
  if (!value) return settings.BACKEND_WS_URL
  let url
  try { url = new URL(value) } catch { /* Reject below without printing the input. */ }
  if (!url || companyHost(url.hostname) || !['ws:', 'wss:'].includes(url.protocol) || url.username || url.password ||
      url.pathname !== '/' || url.search || url.hash) {
    throw new Error('BACKEND_WS_URL must be an empty string or a WebSocket origin')
  }
  return url.origin
}

export function configure(environment) {
  const BACKEND_WS_URL = relayUrl(environment.BACKEND_WS_URL)
  Object.assign(environment, settings, { BACKEND_WS_URL })
}
