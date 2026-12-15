# `hosts/proc`

Process daemon building blocks: the local IPC wire format, v1 message
types and golden fixtures, and the sans-IO journal and process-table core.

| Child | Responsibility |
|---|---|
| `wire` | TLV frame codec with incremental splitting and strict bounds |
| `ipc` | v1 request/reply messages, process value types, and golden fixtures |
| `state` | in-memory journals, budget eviction, trim, gap reads, and process tables |
