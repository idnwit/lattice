# 07 — Pairing invite

Status: draft
Owns: the one-time invite of a worker, how a deck proves it, when each side saves the other, and the control socket of a running node.

Abstract: this child of [07-pairing.md](07-pairing.md) pairs a deck and a worker with one copy. The worker opens an invite and waits, the user pastes its text into the deck, and both sides finish together. Neither side saves anything before the two are really connected. Rule numbers continue the parent's sequence.

```mermaid
sequenceDiagram
    participant U as user
    participant W as worker
    participant D as deck
    U->>W: lattice pair
    W-->>U: pair info with a one-time secret, then waits
    U->>D: paste, Connect
    D->>W: connect with the secret and the deck's name
    W->>W: saves the deck
    D->>D: saves the worker
    W-->>U: paired, command ends
    D-->>U: paired, dialog closes
```

## Invite

- PAIR-60: `lattice pair` asks the running worker for an invite, prints its payload, and waits for the result.
- PAIR-61: An invite is one random secret of 16 bytes that lives in memory only.
- PAIR-62: A worker holds at most one invite, and a new one replaces the old one.
- PAIR-63: An invite ends when a deck is paired with it, when the command that opened it ends, or after `PAIR_INVITE_TTL`.
- PAIR-64: The deck sends the secret only inside the encrypted first handshake message to the worker's own key, so neither the relay nor another node can read it.
- PAIR-79: With the secret the deck sends its own name, which follows PAIR-10 and is at most `MAX_PAIR_NAME_BYTES` long, and the worker saves it with the peer.
- PAIR-80: The deck's name is `[node] name`, or the host name of its computer without one, or empty when neither is usable.
- PAIR-65: A worker accepts a handshake from an unknown peer only when it carries the secret of the open invite.
- PAIR-66: The first peer that proves the secret holds the invite, and no other peer can use it.

## Saving

- PAIR-67: A side saves the other only at their first authenticated connection, with one atomic write per PAIR-18 of [07-pairing-config.md](07-pairing-config.md).
- PAIR-68: The deck gives up after `PAIR_CONNECT_TTL` without a connection and forgets the worker.
- PAIR-69: A failed or expired attempt leaves the config, the other peers, and an earlier pairing with the same peer as they were.
- PAIR-70: When the write fails, that side drops the connection, forgets the peer, and reports `config.io`.
- PAIR-71: Neither side needs a restart, and both report success with the other's name.
- PAIR-72: Pairing a known peer again replaces its name and addresses.

## Control socket

- PAIR-73: A running node listens on the local socket `NODE_SOCKET` for its data dir, which only its own user can open.
- PAIR-74: While a node runs, `lattice pair` reaches it through this socket, and without a running worker it fails as `node.not_running`.
- PAIR-78: Without an explicit data dir, `lattice pair` uses the default one of PAIR-15, or `lattice-worker` beside it when only that one holds a worker.
- PAIR-75: A node whose data dir already has an answering socket fails to start as `node.in_use`.

| Error class | Meaning |
|---|---|
| `pair.timeout` | the invite or the connection attempt ended without a pairing |
| `node.not_running` | no worker runs for this data dir |
| `node.in_use` | another process already runs this data dir |

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `PAIR_INVITE_TTL` | how long a worker waits with an open invite | 300 s, code const |
| `PAIR_CONNECT_TTL` | how long a deck tries after `Connect` | 60 s, code const |
| `MAX_PAIR_NAME_BYTES` | longest deck name in the handshake, in UTF-8 bytes | 64, code const |
| `NODE_SOCKET` | name of the control socket | code const |
