import { expect, it } from 'vitest'
import { emptyPorts, type CoreApi } from '../core/api.js'
import { SHARE_REQUESTS, startSharing } from './sharing.js'

it('refuses legacy share requests without reading an account or opening a link', async () => {
  const requests = startSharing({} as CoreApi, emptyPorts())
  for (const type of SHARE_REQUESTS) {
    expect(await requests[type]!({}, {} as never)).toEqual({ error: 'SHARING_UNAVAILABLE' })
  }
})
