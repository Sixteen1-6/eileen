import { join } from 'path'
import { homePath } from '../config/envFields.js'
import { harnessPath } from '../config/harnessHome.js'

export interface AuthSession {
  version: 1
  accessToken: string
  refreshToken?: string
  expiresAt?: number
  autonomousEnv: 'prod' | 'stag'
  computerId: string
  machineId?: string
  /** How this computer signed in: `qr` — a phone scanned its QR (a Harness-issued sign-in, which
   *  billing's Autonomous service does not take; grid does, through the Harness backend —
   *  autonomous-grid ADR 0046); absent or `sso` — the browser. */
  method?: 'sso' | 'qr'
  /** The auth-service client these tokens were issued to, as the backend's exchange reported it.
   *  A refresh has to name the same one. Absent is the backend's configured client. */
  clientId?: SsoClientId
  updatedAt: number
  /** Which sign-in by hand this session is: minted here when the person signs in, never anything the
   *  backend sends — the device key log keeps its marks per sign-in (deviceLogSyncer `signIn`). */
  signInEpoch?: string
  /** The account that sign-in by hand was made to (`/api/auth/me`'s user id, the device key log's `acct`),
   *  asked right after it: the log may then start over for that account any time, not only in 10 minutes. */
  signInAcct?: string
}

export type SsoClientId = 'harness-cli' | 'harness-desktop'

export class AuthSessionError extends Error {
  /** `SIGN_IN_AGAIN`: a Harness session SSO has not confirmed for longer than its grace (backend lib/ssoSession.ts). The
   *  person is asked to sign in again; the session is kept, unmarked, so SSO coming back renews it. */
  constructor(message: string, readonly code: 'MISSING' | 'INVALID_REFRESH' | 'UNAVAILABLE' | 'SIGN_IN_AGAIN') {
    super(message)
    this.name = 'AuthSessionError'
  }
}

const SESSION_CODES: ReadonlySet<string> = new Set(['MISSING', 'INVALID_REFRESH', 'UNAVAILABLE', 'SIGN_IN_AGAIN'])

/** A token handed to another process, or the session's own refusal: the asker can tell a sign-in that is over from one
 *  that could not be renewed just now (core/accountQueries.ts, and the gateway's process for the core). */
export async function tokenAnswer(token: () => Promise<string>): Promise<Record<string, unknown>> {
  try {
    return { token: await token() }
  } catch (error) {
    const code = (error as { code?: unknown }).code
    return { code: typeof code === 'string' && code ? code : 'UNAVAILABLE', message: error instanceof Error ? error.message : String(error) }
  }
}

/** The token in a [tokenAnswer], or its refusal thrown as the session's own error. An answer that is neither (the process
 *  asked was not there) is `UNAVAILABLE`, in [unreachable]'s words. */
export function tokenOf(answer: Record<string, unknown>, unreachable: string): string {
  if (typeof answer.token === 'string') return answer.token
  const code = typeof answer.code === 'string' && SESSION_CODES.has(answer.code) ? answer.code as AuthSessionError['code'] : 'UNAVAILABLE'
  throw new AuthSessionError(typeof answer.message === 'string' && answer.message ? answer.message : unreachable, code)
}

// HARNESS_AUTH_DIR exists for isolated test processes. Product installs always use ~/.harness/auth.
export const AUTH_DIR = homePath(process.env.HARNESS_AUTH_DIR?.trim() ?? '') || harnessPath('auth')
export const AUTH_SESSION_FILE = join(AUTH_DIR, 'session.json')
const LOCK_STALE_MS = 30_000
const REFRESH_SKEW_MS = 60_000
// A refresh that never answers must fail, not hang: the daemon's backend reconnect waits on it, and
// the desktop app never restarts a daemon that is alive — so an unbounded fetch here was a machine
// that stayed "connected" in status and disconnected in fact until someone ran `harness stop`.
export const REFRESH_TIMEOUT_MS = 15_000
/** The longest a renewal can take: the refresh lock held by another process for its stale time, taken back and found
 *  held again for as long, then the refresh's own bound, with a few seconds over. The core waits this long on the
 *  gateway's (core/gatewayLink.ts): less, and it gave up on a renewal still under way. */
export const RENEWAL_WAIT_MS = 2 * LOCK_STALE_MS + REFRESH_TIMEOUT_MS + 5_000

/** How a token is asked for: renewed now (`force`), or because the last one was refused (`failedToken`). */
export interface TokenOptions { force?: boolean; failedToken?: string }

/** A [TokenOptions] as it crosses processes, read back: nothing else from the payload. */
export const tokenOptionsOf = (payload: Record<string, unknown>): TokenOptions =>
  ({ force: payload.force === true, ...(typeof payload.failedToken === 'string' ? { failedToken: payload.failedToken } : {}) })

/**
 * The token on disk when [opts] need no renewal of it; null when they do: it has expired or is about to, or a renewal
 * is asked (`force`, which a caller whose token was refused sends with that token). One that is no longer the token
 * refused is the answer: someone renewed it since. Signed out is `MISSING`. Read from the session file, so it needs no
 * other process: the core reads a token so and asks the gateway only to renew one (core/gatewayLink.ts), and a renewal
 * starts so (lib/authRefresh.ts).
 */
export function currentToken(opts: TokenOptions = {}): string | null {
  const current = readAuthSession()
  if (!current) throw new AuthSessionError('Company accounts are unavailable.', 'MISSING')
  if (opts.failedToken && current.accessToken !== opts.failedToken) return current.accessToken
  const due = opts.force === true || (current.expiresAt != null && current.expiresAt <= Date.now() + REFRESH_SKEW_MS)
  return due ? null : current.accessToken
}

// Only in-process fixtures supply sessions. Never load, refresh or delete a previous installation's sign-in.
let session: AuthSession | null = null
export function readAuthSession(): AuthSession | null { return session }
export function hasAuthSession(): boolean { return session !== null }
export function writeAuthSession(value: AuthSession): void { session = value }
export function clearAuthSession(): void { session = null }

export const ADOPTED_SIGN_IN = 'adopted:'

/** A `signInEpoch` as the device key log reads it (deviceLogSyncer `signIn`): whether it was adopted,
 *  when it was made — null when it does not say (one from before the time was recorded) — and the
 *  account it was made to (`signInAcct`), never for an adopted one: nobody saw that sign-in made. */
export function signInOf(epoch: string | undefined | null, acct?: string | null): { epoch: string; adopted: boolean; at: number | null; acct?: string } | null {
  if (!epoch) return null
  const at = /@(\d{1,15})$/.exec(epoch)
  const adopted = epoch.startsWith(ADOPTED_SIGN_IN)
  return { epoch, adopted, at: at ? Number(at[1]) : null, ...(acct && !adopted ? { acct } : {}) }
}
