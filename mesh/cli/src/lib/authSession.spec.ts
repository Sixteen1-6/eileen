import { describe, expect, it } from 'vitest'
import { AuthSessionError, currentToken, hasAuthSession, readAuthSession, signInOf, tokenAnswer, tokenOf } from './authSession.js'
import { AuthSessionManager } from './authRefresh.js'

it('starts signed out with no adopted identity or token to renew', () => {
  expect(hasAuthSession()).toBe(false)
  expect(signInOf(readAuthSession()?.signInEpoch)).toBeNull()
  expect(() => currentToken()).toThrow(expect.objectContaining({ code: 'MISSING' }))
})

it('never asks the relay for an account token', async () => {
  await expect(new AuthSessionManager('https://example.invalid').accessToken()).rejects.toMatchObject({ code: 'MISSING' })
})

describe('a token between processes', () => {
  it('is the token, or the refusal with its code and its words', async () => {
    expect(await tokenAnswer(async () => 't-1')).toEqual({ token: 't-1' })
    expect(await tokenAnswer(async () => { throw new AuthSessionError('Run `harness login`.', 'INVALID_REFRESH') })).toEqual({ code: 'INVALID_REFRESH', message: 'Run `harness login`.' })
    // Not the session's own: one that could not be renewed just now.
    expect(await tokenAnswer(async () => { throw new Error('socket hang up') })).toEqual({ code: 'UNAVAILABLE', message: 'socket hang up' })
    expect(await tokenAnswer(async () => { throw 'down' })).toEqual({ code: 'UNAVAILABLE', message: 'down' })
    expect(await tokenAnswer(async () => { throw Object.assign(new Error('odd'), { code: '' }) })).toEqual({ code: 'UNAVAILABLE', message: 'odd' })
  })

  it('reads back as the token, or the session\'s own error; anything else is UNAVAILABLE, in the asker\'s words', () => {
    expect(tokenOf({ token: 't-1' }, 'unused')).toBe('t-1')
    for (const code of ['MISSING', 'INVALID_REFRESH', 'UNAVAILABLE', 'SIGN_IN_AGAIN']) {
      let thrown: unknown
      try { tokenOf({ code, message: `said ${code}` }, 'unused') } catch (error) { thrown = error }
      expect(thrown).toBeInstanceOf(AuthSessionError)
      expect(thrown).toMatchObject({ code, message: `said ${code}` })
    }
    // A code that is not a session's, and an answer that is not one at all (the process was not there).
    expect(() => tokenOf({ code: 'REVOKED_BY_MARS', message: 'odd' }, 'unused')).toThrow(expect.objectContaining({ code: 'UNAVAILABLE', message: 'odd' }))
    expect(() => tokenOf({ error: 'SERVICE_UNAVAILABLE' }, 'the gateway is not running')).toThrow(expect.objectContaining({ code: 'UNAVAILABLE', message: 'the gateway is not running' }))
    expect(() => tokenOf({ token: 7, message: '' }, 'no token')).toThrow(expect.objectContaining({ code: 'UNAVAILABLE', message: 'no token' }))
  })
})

