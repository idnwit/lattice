# `hosts/proc`

Process daemon building blocks: the local IPC wire format, v1 message
types and golden fixtures, the sans-IO journal and process-table core, the
reusable daemon server loop, and the worker-side client and process host
adapters.

| Child | Responsibility |
|---|---|
| `wire` | TLV frame codec with incremental splitting and strict bounds |
| `ipc` | v1 request/reply messages, process value types, and golden fixtures |
| `state` | in-memory journals, budget eviction, trim, gap reads, and process tables |
| `sys` | safe OS boundary for PTYs, process signaling and reaping, subreaper, session scan, and Unix sockets |
| `client` | safe bounded Unix-socket client with `Hello` validation and pollable subscriptions |
| `daemon` | single-threaded poll server loop over proc state, IPC, and the safe OS boundary |
| `host` | daemon-backed wasm-engine process host, template expansion, replay mapping, and journal snapshots |
