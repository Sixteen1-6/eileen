import { expect, it, vi } from 'vitest'
import { currentDshRegistry, refreshDshRegistry } from './catalog.js'
import { cloneInstall } from './install.js'

it('reads the bundled catalog without checking for an online version', async () => {
  const request = vi.spyOn(globalThis, 'fetch')
  try {
    expect(await refreshDshRegistry(true)).toEqual(currentDshRegistry())
    expect(request).not.toHaveBeenCalled()
  } finally { request.mockRestore() }
})

it('refuses remote sources before asking Git for them', async () => {
  for (const source of ['https://example.invalid/store', 'git@example.invalid:repo', 'ssh://example.invalid']) {
    expect(await cloneInstall(source, undefined, undefined, undefined)).toMatchObject({ error: 'INVALID_SOURCE' })
  }
})
