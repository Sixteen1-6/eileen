// Install once, before an entry point loads its clients. Check destinations before
// DNS so a refused download cannot even send its host to an outside resolver.
import { BlockList, isIP, Socket } from 'node:net'
import { Socket as Datagram } from 'node:dgram'
import { relayUrl } from './settings.mjs'

const local = new BlockList()
for (const [address, prefix] of [
  ['127.0.0.0', 8], ['10.0.0.0', 8], ['172.16.0.0', 12],
  ['192.168.0.0', 16], ['169.254.0.0', 16],
  ['::1', 128], ['fc00::', 7], ['fe80::', 10],
]) local.addSubnet(address, prefix, isIP(address) === 6 ? 'ipv6' : 'ipv4')

function hostName(value) {
  return String(value).toLowerCase().replace(/^\[|\]$/g, '').replace(/\.$/, '')
}

export function permitted(host, port, transport, relay = process.env.BACKEND_WS_URL) {
  const name = hostName(host || 'localhost')
  if (name === 'localhost') return true
  const family = isIP(name)
  if (family && local.check(name, family === 6 ? 'ipv6' : 'ipv4')) return true
  if (transport === 'udp') {
    return Number(port) === 5353 && (name === '224.0.0.251' || name === 'ff02::fb')
  }
  if (!relay) return false
  const url = new URL(relayUrl(relay))
  return name === hostName(url.hostname) && Number(port) === Number(url.port || (url.protocol === 'wss:' ? 443 : 80))
}

function refuse() {
  return Object.assign(new Error('Mesh allows only local connections and the configured relay'), { code: 'EACCES' })
}

const connect = Socket.prototype.connect
Socket.prototype.connect = function (...args) {
  // net.connect and tls.connect can pass a normalized [options, callback] tuple.
  const [target, host] = Array.isArray(args[0]) ? args[0] : args
  const options = typeof target === 'object' ? target
    : typeof target === 'string' && !/^\d+$/.test(target) ? { path: target }
    : { port: target, host: typeof host === 'string' ? host : undefined }
  if (!options.path && !permitted(options.host, options.port, 'tcp')) {
    // Match Socket's asynchronous errors, including clients that attach a
    // listener to the socket returned by connect().
    process.nextTick(() => this.destroy(refuse()))
    return this
  }
  return connect.apply(this, args)
}

const associate = Datagram.prototype.connect
Datagram.prototype.connect = function (port, address, callback) {
  if (!permitted(typeof address === 'string' ? address : undefined, port, 'udp')) throw refuse()
  return associate.apply(this, arguments)
}

const send = Datagram.prototype.send
Datagram.prototype.send = function (...args) {
  // send(message[, offset, length][, port[, address]][, callback])
  const index = typeof args[2] === 'number' && typeof args[3] === 'number' ? 3 : 1
  const address = args[index + 1]
  if (typeof address === 'string' && !permitted(address, args[index], 'udp')) throw refuse()
  return send.apply(this, args)
}
