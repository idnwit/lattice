# Connectivity relay contract

Status: draft
Owns: relay authentication, registration, discovery, forwarding, conn_id scoping, and observed-address behavior for [01-connectivity.md](01-connectivity.md).

Abstract: the relay is an untrusted UDP forwarding mechanism. It verifies peer identity only at connect, copies payload bytes verbatim afterward, and scopes every conn_id to one live relay connection.

| Message | Content | Reply |
|---|---|---|
| connect-hello | `peer_id` | fresh random single-use challenge nonce |
| connect-proof | `peer_id` + challenge nonce + signature | `conn_id: u32` + sender's observed external address |
| discovery | target `peer_id` | target's `conn_id` or not-found |
| forward | request: dest `conn_id: u32` + bytes; delivery: src `conn_id: u32` + bytes | — |

- CX-5: The relay verifies `peer_id` ownership at `connect`, and only there; `discovery` and `forward` are unauthenticated relay-routing operations.
- CX-11: `peer_id` is a one-to-one encoding of the public key: binary form is the 32 public-key bytes, and canonical text form is exactly 64 lowercase hexadecimal characters; decoders reject wrong lengths, non-hex characters, and uppercase hex.
- CX-12: The relay issues a fresh random single-use challenge nonce, and the connect proof is an ed25519 signature by the sent `peer_id` over the domain-separated bytes `lattice/1 relay-connect` followed by that nonce.
- CX-50: Unknown, expired, repeated, or badly signed challenges are rejected, and pending challenges are bounded in count and lifetime without installing peer state.
- CX-13: Forward-request carries the destination conn_id, delivery toward the receiver carries the source conn_id alongside the payload, and the receiver maps conn_id→peer_id using its own discovery results.
- CX-15: The relay copies payload bytes verbatim and never inspects them.
- CX-16: A conn_id is relay-assigned, unique per live registration, and invalidated when that registration disconnects; after the node's own relay reconnect all discoveries are re-run.
- CX-17: While using a relay, the node refreshes the registration every `RELAY_KEEPALIVE` with a lightweight refresh that keeps conn_id stable, independent of per-peer pings.
- CX-27: A conn_id is meaningful only within the one relay connection it was issued or learned on; discovery results and forwarded-datagram peer attribution are scoped by that relay connection, never globally.
- CX-30: The node adopts the observed external address from its connect reply as a direct-chain candidate for itself and carries it in addr-exchange payloads.
- CX-62: When a relay endpoint is configured, connectivity eagerly establishes, maintains, and retries relay registration independent of peer initiation so the node remains discoverable.
