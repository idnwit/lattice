# 03 — Identity and security

Status: historical pre-greenfield design reference — archived design reference, not normative. Where this doc conflicts with [../specs/](../specs/), the specs win. Former status: draft
Owns: node keys, device list, content keys, access control, pairing crypto.

## Summary

Every node (worker or deck) is an ed25519 key. The key is also its transport address (NodeId).
A user is a **signed device list**. Membership in that list is the only authority.

## Keys

| Key | Held by | Purpose |
|---|---|---|
| Node key (ed25519) | each worker and deck | Transport identity, signing changes |
| Node agreement key (X25519) | each node | Receive sealed content keys (HPKE) |
| User content key (XChaCha20-Poly1305), per epoch | every member node | Encrypt stored data (snapshots, Doc logs, blobs) |
| Recovery key (optional) | user, offline | Re-root the device list if all devices are lost |

## Device list

- A hash chain of entries: `AddNode{key, kind: worker|deck, name, caps}`, `RemoveNode{key}`, `Rotate{epoch}`.
- Each entry is signed by a node already in the list (or the recovery key).
- Every node holds the chain. `Hello` carries the chain head so peers detect divergence.
- Pattern: Keybase sigchain / Matrix cross-signing. Not MLS in v1.

## Content key epochs

1. On create, the first device generates the content key and seals it to itself.
2. `AddNode` seals the current key to the new node's X25519 key (HPKE).
3. `RemoveNode` triggers `Rotate`: new key, sealed to remaining nodes. Old ciphertext stays readable by the removed node; accepted for v1.

## Access control

1. A worker accepts a connection only if the remote NodeId is in the device list.
2. Per-node caps (TBD: which?) can restrict a deck, e.g. view-only.
3. SSH access (feature spec 08) is a separate cap granted per deck node.
4. Apps get permissions from their manifest, enforced by the host (apps.md). Node trust does not imply app trust.

## Pairing

Flow and files: [specs/core/01-connectivity.md](../specs/core/01-connectivity.md) (D47).

1. `lattice pair` on the worker makes connect info: the worker's contact (which names its NodeId), a `pair-id` (UUID) and a 32-byte random one-time pair-key. The worker stops accepting the pair-key after `PAIR_TTL` = 300 s (proposed).
2. The user pastes the connect info into the deck. The deck dials the worker through the worker's relay, or at `ip:port` with relay `none`, and pins the worker NodeId (D66).
3. In that session the deck sends `PairRequest{pair_id, deck_id, name, mac}`: a keyed hash under the pair-key, never the pair-key. `deck_id` is the deck's NodeId (its public key); the worker checks it against the handshake.
4. Both sides store the other's key: the worker in its allowlist (M1) or the device list (M2.6) before it sends `PairOk`, the deck in its worker list on `PairOk`. A lost `PairOk` leaves a worker entry the deck does not list: availability only, no access (specs/core/01-connectivity.md, Pairing flow).
5. Pair-keys are single-use. The worker alone enforces the expiry, so deck clock skew never matters.

With a relay, the connect info carries the worker's public address instead of `ip:port` (specs/core/01-connectivity.md › Contact; specs/core/01-connectivity.md rule 17). The relay sees the pairing as ciphertext only. The address carries no relay id (D54, D65): a relay is an untrusted channel, and TLS still pins the worker NodeId from the connect info.

TBD (M2.6): does the device list still need a PAKE when the secret travels only inside a pinned session?

No account server is needed for any of this. TBD: do we also want an optional account (email/OAuth) for discovery and billing? See decisions.md.

## Threat notes

- Relay or storage compromise: sees ciphertext, sizes, timing, NodeIds. Cannot read or forge.
- Stolen device: has the content key. Remove it from another device → rotate.
- Malicious app: limited by WASM sandbox and permission manifest.
- Secrets never go into logs (`.rules/engineering.md`).
- The relay is an untrusted channel (D65). It has no id and no pin. The relay sees metadata only (who registers, from where, when). Node keys authenticate every peer end to end; a wrong relay can refuse or delay a registration (denial of service), never read or forge content.
- The dial rule adds two exposures (specs/core/01-connectivity.md, rules 19a and 19b). A node dials through a peer's relay (D54) with no id to check (D65):
  - The relay probe goes to any `host:port` from a contact. It carries no NodeId and no signature (01-transport.md, Relay rule 29), so it reveals only the dialer's IP and that it dials. The NodeId goes out only in the registration, after the address answered as a relay.
  - D64 replaces the race by one flight of an anonymous relay probe and a link `INIT` (owner decision); a signed `REGISTER` goes only after a `COOKIE`, and a Noise_IK link handshake ([16-link-handshake.md](16-link-handshake.md)) follows: a forged `COOKIE` costs that one dial, but a forged node answer needs the target's key. A relay that forwards the real node's `RESP` only makes the dialer treat `host:port` as the node; the session stays end to end. Until then:
  - The race lets an on-path attacker answer first with a forged `COOKIE`. That makes the dialer treat a node's `host:port` as a relay. The cost is that one dial, since nothing is kept: no pin, no id. An attacker on the path of every dial can deny service anyway.
- Link handshake (D64): Noise_IK with the X25519 image of each node key; the `INIT` encrypts the dialer's identity to the target, so on any path only the target learns it. A relay sees the dialer's NodeId only in its own `REGISTER`, sent only to an address that answered as that relay. An 8-byte `tag`, keyed from the static-static Diffie-Hellman and fresh per `INIT` (random bytes for an untrusted pair), lets pairs the host trusts keep their share of the handshake budget under a flood; it links no two handshakes and does not show whether a pair is trusted. An `INIT` whose static key is not the image of its NodeId is dropped, so `accept` yields the NodeId whose key ran the handshake. `mac1` drops senders that do not know the target's NodeId; under load `mac2` and a cookie prove return routability before any Diffie-Hellman. Peers are created only after key confirmation. Link control (pings, `CANDIDATES`) is encrypted and authenticated under session keys, so the relay no longer sees LAN addresses and cannot forge a `PONG`. `UNKNOWN_INDEX` is unauthenticated but only starts a handshake. Peers verify each other's NodeId twice: in the link handshake and in TLS. Key compromise impersonation: a stolen node secret passes the link handshake to that node as any initiator (Noise_IK), but TLS still needs the initiator's own signature, so no connection opens. One key now serves ed25519 and X25519; torsion and non-canonical NodeIds and all-zero Diffie-Hellman results are refused; `−A` is usable only by `A`'s holder (16-link-handshake.md, rules 1–7).
- A relay key change or reinstall needs no action: no node pins a relay key (D65). No contact or pairing changes (specs/features/settings.md, rules 31a and 44 are removed).
