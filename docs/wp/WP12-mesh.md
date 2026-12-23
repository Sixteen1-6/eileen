# WP12: Mesh

The living plan for work package 12 of [BUILD.md section 6.13](../BUILD.md#613-wp12-mesh-agents-on-every-computer).
The design is decision [D96](../DECISIONS.md#d96-mesh-is-eileens-own-rust-node-and-link-the-openharness-import-is-not-merged)
and [the Mesh study](../research/2026-12-mesh-core.md).

## Goal

Claude on one of a person's computers starts and drives coding agents on another. Each computer runs
Eileen's own node, and they talk over Eileen's own encrypted link.

## Files

WP12 owns `crates/eileen-mesh`, the `eileen mesh` subcommands, Mesh's fuzz targets with their corpora,
`scenarios/mesh/` and this file. Contracts types, the supervisor's node mode, the `eileen mesh` entry in
`eileen-cli` and every pin go in by amendment.

## Stages

| Stage | State |
|---|---|
| S1, link | the link itself, without IO, is built (2026-12-23); its fuzz target `mesh_link` too; simulator scenarios, the key store and TCP are next |
| S2, node and Claude | not started; needs the node's messages, below |
| S3, Codex and the other routes | not started |
| S4, relay and discovery | not started |
| S5, phone | not started |
| OpenHarness backend | its protocol client is built (#308, #340, #364, #419); the backend trait is not |

Acceptance and the gate's measurements go here as they are taken. None has been taken yet. The gate falls
on 2027-01-10, four weeks after D96. Until a row changes, the parity matrix stays in
[the study, section 12.2](../research/2026-12-mesh-core.md#122-parity-matrix).

## The link, as built

`eileen_mesh::link` holds it; its module docs say how it works and what each limit is. The choices the
study left open:

- **The version is chosen, not announced.** Before any encryption the dialer lists the link versions it
  speaks and the listener picks one. A version covers everything after that, the cipher included, so the
  whole link can be replaced while the two computers run different releases. Both messages are bound into
  the handshake, so nobody on the path can force an older version. Every dialer also offers a version
  that will never exist, so that no listener comes to rely on knowing them all.
- **The listener is not told who calls.** `Noise_KK` needs both keys before the first message. A
  fingerprint sent in the clear would tell an onlooker which machines a person has, so the listener tries
  its pinned keys, at most 16.
- **Two proofs and two approvals.** After either handshake each end sends an encrypted record that proves
  it finished. Pairing then waits for both people to approve, and only then does either end learn a key
  to pin. A pairing line carries no message.
- **One attempt per code.** The first connection that asks to pair takes the offer, whatever comes of it,
  and the next offer waits 5 s, doubling to 5 minutes, until a pairing works.
- **Typing mistakes.** Letters that look alike read as one. A wrong but valid letter costs the code its
  one attempt. A check letter would catch it, but would take 5 of the 100 bits.

The `mesh_link` fuzz target feeds either end a stranger's bytes, and lets the input drive two honest ends
with someone on the path. It cannot yet play a paired machine that breaks the rules, nor one that is
wrong in the same way at both ends; the unit tests in `link::tests` hold those.

## Prior art

Read in their code on 2026-12-23.

| Project | Read | Taken | Better here |
|---|---|---|---|
| Tailscale (`control/controlbase`, 71dd0c8) | `conn.go`, `messages.go`, `fuzz_test.go` | a failed decryption ends the connection for good; the version is bound into the handshake | the version is chosen from a list; a close is told apart from a cut |
| rust-libp2p (`transports/noise`, d1d9a59) | `io/framed.rs`, `io/handshake.rs` | a two-byte length before each Noise message | a frame past its limit is refused from its header, not held up to 64 KiB |
| rust-lightning (`ln/peer_channel_encryptor.rs`, e1f7f04) | the whole file | a new key every so many records in each direction | none needed |
| Paseo (`packages/relay`, bc15df2) | `crypto.ts`, `encrypted-channel.ts` | refusing an all-zero key agreement | keys with forward secrecy on both sides, counters instead of random nonces, and the listener proves itself before the dialer sends anything |
| `snow` 0.10.3 | `builder.rs`, `handshakestate.rs`, `resolvers/default.rs` | the handshakes and the ciphers | the caller's randomness, served once; the all-zero check, which `snow` leaves to its caller |

## What comes next, and what it must keep open

Two computers are never updated at the same moment, so the layer above the link has to bend too:

1. The first message each way names the node protocol's version and capabilities, apart from the link's.
   An unknown field is ignored, an unknown request is answered "not supported", and an unknown event is
   never fatal. A test replays the last release's recorded messages against the current node.
2. A machine is a random id that owns keys, and a pin is stored as the machine's id, the key's type and
   its bytes. A key or an algorithm can then change without pairing again.
3. An agent's route is an open string that a node advertises with its version and capabilities. Nothing
   in the messages or in `MeshBackend` is one vendor's or OpenHarness's own.
4. The relay forwards by an opaque id and a length, and reads nothing else.

## Not covered

- Secret keys are not wiped from memory when a line ends; `snow` copies them where Eileen cannot reach.
- The link is Eileen's own composition and has had no outside review.
