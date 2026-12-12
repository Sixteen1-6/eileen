import test from 'node:test'
import assert from 'node:assert/strict'
import net from 'node:net'
import dgram from 'node:dgram'
import { once } from 'node:events'
import { relayUrl } from './settings.mjs'
import { permitted } from './network.mjs'

test('LAN addresses, IPv6 and only the configured relay port are allowed', () => {
  for (const host of ['localhost', '127.0.0.1', '10.1.1.1', '172.31.0.1', '192.168.1.2', '169.254.5.1',
    '::1', 'fd00::a', 'fe80::1', '::ffff:192.168.1.5']) assert.ok(permitted(host, 12, 'tcp', ''), host)
  for (const host of ['172.32.0.1', 'public.invalid', '192.0.2.1', '2001:db8::1', '::ffff:192.0.2.1']) {
    assert.equal(permitted(host, 443, 'tcp', ''), false, host)
  }
  assert.ok(permitted('relay.example', 443, 'tcp', 'wss://relay.example'))
  assert.equal(permitted('relay.example', 443, 'tcp', 'wss://relay.example:9443'), false)
  assert.equal(permitted('relay.example', 443, 'udp', 'wss://relay.example'), false)
  assert.ok(permitted('224.0.0.251', 5353, 'udp'))
  assert.equal(permitted('224.0.0.251', 80, 'udp'), false)
})

test('invalid, inherited company and credential-bearing relay URLs are refused', () => {
  for (const input of ['https://example.org', 'wss://user@example.org', 'ws://example.org/path',
    'ws://example.org?token=a', 'wss://old.' + ['autonomous', 'ai'].join('.') + '.',
    'ws://' + ['autonomousdev', 'xyz'].join('.')]) assert.throws(() => relayUrl(input))
})

test('socket clients fail before resolution, including fetch and both UDP send signatures', async () => {
  let lookedUp = false
  const socket = net.connect({ host: 'public.invalid', port: 80, lookup() { lookedUp = true } })
  const [error] = await once(socket, 'error')
  assert.equal(error.code, 'EACCES')
  assert.equal(lookedUp, false)
  await assert.rejects(fetch('https://public.invalid'), error => error.cause?.code === 'EACCES')
  const udp = dgram.createSocket('udp4')
  try {
    assert.throws(() => udp.connect(53, '192.0.2.1'), { code: 'EACCES' })
    assert.throws(() => udp.send('a', 53, '192.0.2.1'), { code: 'EACCES' })
    assert.throws(() => udp.send(Buffer.from('a'), 0, 1, 53, '192.0.2.1'), { code: 'EACCES' })
  } finally { udp.close() }
})

test('real TCP loopback and local IPC still accept connections', { timeout: 5000 }, async () => {
  const pipe = process.platform === 'win32'
    ? '\\\\.\\pipe\\mesh-' + process.pid : './mesh-' + process.pid + '.sock'
  for (const endpoint of [{ port: 0, host: '127.0.0.1' }, { path: pipe }]) {
    const server = net.createServer(peer => peer.end('local'))
    try {
      server.listen(endpoint)
      await once(server, 'listening')
      const socket = net.connect(endpoint.path ? endpoint : { ...endpoint, port: server.address().port })
      let data = ''
      for await (const chunk of socket) data += chunk
      assert.equal(data, 'local')
    } finally {
      server.close()
    }
  }
})
