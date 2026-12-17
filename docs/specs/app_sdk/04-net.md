# Outbound network capability

Status: draft
Owns: the 1.3.0 async `net` capability for outbound TCP streams: connection targets, stream behavior, host and port permissions, DNS and loopback policy, bounds, cancellation, and errors.

Abstract: the `net` capability lets a runner open outbound TCP connections to manifest-declared `host:port` targets. It exposes no listener, bind, inbound, or raw socket authority. The permission wrapper of [15-wasm-runtime-capabilities.md](15-wasm-runtime-capabilities.md) checks every connection and every stream operation.

## Surface
| Method | Access | Behavior |
|---|---|---|
| `connect(host, port)` | any | Opens one TCP connection to a declared target |
| `tcp-stream.read(max)` | read | Reads up to `max` bytes, empty at EOF |
| `tcp-stream.write(bytes)` | write | Writes all bytes and returns the count |
| `tcp-stream.shutdown()` | write | Shuts down the write half of the connection |

- NET-1: The capability supports outbound TCP client connections only.
- NET-2: Listening, binding, incoming connections, UDP, and raw sockets have no capability surface.
- NET-3: A target is the exact canonical pair `host:port` within a declared `net` resource at global or project level.
- NET-4: Host spelling is an ASCII DNS name, dotted IPv4 literal, or bracketed IPv6 literal, canonicalized as in NET-5, NET-6, and PERM-12.
- NET-5: DNS names canonicalize to lowercase ASCII labels with no leading or trailing dot and no bracket characters.
- NET-6: An IP literal canonicalizes through its standard numeric form with a bracketed IPv6 request host unbracketed for matching, and the port is in `1..=65535`.
- NET-7: A request host and port must match one declared target exactly after canonicalization and PERM-12.
- NET-8: Every host string is bounded by `NET_HOST_MAX_BYTES` bytes.
- NET-9: A project-level target applies only with a bound project, and a global target applies in every instance mode.
- NET-10: `connect` requires a matching target with any access mode, and stream reads or writes require their matching direction bit.
- NET-11: A read or write chunk larger than `MAX_TRANSFER_CHUNK_BYTES` fails with `too-large`, and guest adapters split larger buffers into bounded requests.
- NET-12: One connection attempt, including DNS lookup and every per-address connect, shares one deadline bounded by `NET_CONNECT_TIMEOUT_MS` aligned with `MAX_CALL_TIME_MS`.
- NET-13: A literal IP target connects to that exact literal address, including loopback or private addresses.
- NET-14: A DNS-name target resolves once through the configured resolver, system resolver by default, and never re-resolves during that connection attempt.
- NET-15: Any resolved address that is loopback, unspecified, multicast, broadcast, link-local, private, shared-space, or IPv4-mapped to a forbidden address fails the attempt with `denied`.
- NET-16: A DNS result with no addresses fails with `dns`, and connection failures fail with `connect-failed`.
- NET-17: The provider connects only to the addresses from that one resolution, so DNS rebinding cannot redirect the socket.
- NET-18: Stream reads return at most `max-bytes` bytes, and an empty list signals EOF; peer close, reset, or broken pipe maps to `closed` and other local read failures map to `io`.
- NET-19: Stream writes write all supplied bytes and return the byte count; peer close, reset, or broken pipe maps to `closed` and other local write failures map to `io`.
- NET-20: Stream shutdown closes the write half, and dropping the resource handle closes the connection.
- NET-21: One stream handle supports one in-flight operation, and a concurrent operation on the same handle fails with `denied`.
- NET-22: Each call buffers at most one chunk, and the capability has no unbounded queue or background reader.
- NET-23: Cancelling a task or export cancels its awaited provider future, and the host closes streams whose handles are dropped or whose instance dies.
- NET-24: No stream write or connection continues after its owning export returns.
- NET-25: Network calls are allowed only during the export stages of [15-wasm-runtime-async.md](15-wasm-runtime-async.md), and a `query` stage returns `denied`.
- NET-26: Network targets and operations in a `worker`-mode instance require global-level resources.
- NET-27: A deadline expiry during DNS resolution fails with `dns`, and a deadline expiry during address connection fails with `connect-failed`.

| Error | Meaning |
|---|---|
| `denied` | Policy, level, forbidden address, or concurrency refusal |
| `invalid-target` | Malformed host or port or level target mismatch |
| `dns` | DNS failure or empty resolution |
| `connect-failed` | TCP connection attempt failed or timed out |
| `closed` | Peer closed the stream or shutdown failed |
| `too-large` | Chunk exceeds `MAX_TRANSFER_CHUNK_BYTES` |
| `io` | Other local network failure |

| Constant | Meaning | Value |
|---|---|---|
| `NET_HOST_MAX_BYTES` | Largest canonical host text | code const |
| `NET_CONNECT_TIMEOUT_MS` | Largest total connection attempt including DNS | code const |

## Open questions
- TBD: do built-in apps later need UDP, TLS, or a declared listener capability, and what resource syntax would they use?
