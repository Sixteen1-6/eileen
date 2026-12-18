import test from 'node:test'
import assert from 'node:assert/strict'
import { hostsIn, auditLicenses } from './audit.mjs'
import { companyHost } from './settings.mjs'

test('reject company URLs in code, bare domains, escaped patterns and the distribution bucket', () => {
  const site = ['autonomous', 'ai'].join('.')
  for (const seed of [`wss://TEST.${site}/ws`, site, site.replace('.', '\\.'), ['s3', 'autonomous', 'upgrade', '3'].join('-')]) {
    assert.ok([...hostsIn(seed)].some(companyHost))
  }
  assert.deepEqual([...hostsIn('https://packages.example:443/path')], ['packages.example'])
})

test('a seeded AGPL dependency fails while an MIT alternative remains valid', () => {
  assert.deepEqual(auditLicenses({ packages: {
    forbidden: { license: 'AGPL-3.0-only' },
    permissive: { license: '(MIT OR GPL-3.0-or-later)' },
    both: { license: '(MIT AND Zlib)' },
    unapproved: { license: 'MPL-2.0' },
    unknown: {},
    mixed: { license: '(MIT AND Proprietary)' },
    workspace: { link: true },
  } }), ['forbidden', 'unapproved', 'unknown', 'mixed'])
})
