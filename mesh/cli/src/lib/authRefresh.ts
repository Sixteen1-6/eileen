import { AuthSessionError, type TokenOptions } from './authSession.js'

/** Older IPC callers still expect a typed refusal. Never exchange a token for a relay connection. */
export class AuthSessionManager {
  constructor(_base: string) {}
  async accessToken(_options?: TokenOptions): Promise<string> {
    throw new AuthSessionError('Company accounts are unavailable.', 'MISSING')
  }
}
