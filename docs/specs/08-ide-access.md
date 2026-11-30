# 08 — IDE access

Status: draft
Owns: SSH through the tunnel, the `*.lattice` host alias, Open in IDE.
Design: [architecture/17-ssh-ingress.md](../architecture/17-ssh-ingress.md), [16-tunnel.md](../architecture/16-tunnel.md). Decision: D60.

## Summary

Desktop IDEs connect to a worker over SSH. An SSH server inside `latticed` answers, reached only through the Lattice tunnel.
No open ports on the worker, no keys to copy. Open in IDE opens the project root.

## Behavior

1. Each worker has a host alias `<worker>.lattice` (`ssh build-01.lattice`).
2. The deck writes `~/.ssh/lattice_config` and adds one `Include` line for it to `~/.ssh/config`.
3. `lattice_config` holds `Host *.lattice` and `ProxyCommand <deck-bin> ssh-proxy %h`. TBD: exact deck binary name and path?
4. `ssh-proxy` is the deck's only CLI subcommand, a narrow exception to D53. It reaches the running deck through a deck control socket and carries the SSH bytes over stdin and stdout. TBD: path and protocol of the deck control socket (11-control-socket.md › Open questions)?
5. The worker never listens for SSH on TCP. Its SSH server accepts only tunnel connections to `Internal{ssh}`.
6. Authentication is the tunnel: a paired device with the SSH grant. The worker asks for no key or password.
7. SSH access is off per device until granted. First use asks: "Allow SSH access to build-01?" → `Cancel` / `Enable & open in VS Code`.
8. The grant equals the power of opening a terminal. Removing the device from the account revokes it (01-pairing.md, rule 21).
9. The SSH server supports `exec`, `shell`, `sftp`, and `direct-tcpip`. Shells run under `latticed-proc`.
9a. When the SSH channel is lost, including on a `latticed` restart, the shell gets `SIGHUP`. The IDE reconnects. TBD: a reattach feature later?
9b. The worker stores the SSH grant per device and checks it on every tunnel to the SSH server.
10. Open in IDE targets: VS Code, Cursor, Zed, JetBrains Gateway. Entry points: file context menu, session right-click, worker panel, and apps through the capability `dev.lattice.deck.ide` (caps/ide.md). The host owns the grant prompt, IDE choice, and URI.
11. Open in IDE opens the project root (12-projects.md):

| IDE | Opens |
|---|---|
| VS Code | `vscode://vscode-remote/ssh-remote+<worker>.lattice<root>` |
| Zed | `zed ssh://<worker>.lattice/<root>` |
| Cursor | TBD |
| JetBrains Gateway | TBD |

12. The worker panel lists live IDE sessions: IDE, path, origin device (`this Mac`, `from Mobile`).
13. Mobile cannot run an IDE. It can hand off to a desktop device ("OPEN IN IDE ON DESKTOP").
14. Fallbacks: `Copy URI`, `Copy ssh command`.

## UI

TBD: design canvas and simulator update (design-change.md): Open in IDE now opens the project root; the grant prompt is unchanged.

## Open questions

- TBD: `Include` placement edge cases (a `Host` or `Match` block before it, a managed or read-only `~/.ssh/config`)?
- TBD: handoff transport from mobile to desktop (cloud push?).
- TBD: does the worker panel's IDE session list come from the SSH server (open channels)?
