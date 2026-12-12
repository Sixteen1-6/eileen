import { expect, it } from 'vitest'
import { fakeCore } from '../testing/fakeCore.js'
import { startRouter } from './router.js'

it('refuses automatic routing without sending the prompt to a model', async () => {
  const request = startRouter(fakeCore()).route_decide!
  expect(await request({ text: 'build' }, { local: true, owner: true })).toEqual({ error: 'ROUTING_UNAVAILABLE' })
})
