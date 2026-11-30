# 19 — Deck proxy and iOS

Status: draft
Owns: the `DeckProxy` listener, the app browser path (`View::browser`), and tunnels on iOS.
Tunnel core and principals: [16-tunnel.md](16-tunnel.md). Host views: [18-capabilities.md](18-capabilities.md) › Host views. Decisions: D60, D61. Sources: [decisions.md](decisions.md) › Sources (iOS tunnels).

## `DeckProxy`

1. `DeckProxy` is an in-app HTTP `CONNECT` proxy, one per deck. It binds `127.0.0.1` only.
2. Each browser view gets its own non-persistent `WKWebsiteDataStore` (proposed). Cookies and storage never cross views, workers, or instances.
3. The view's data store sets `proxyConfigurations` (iOS 17+, macOS 14+) to `DeckProxy`, before first use (known WebKit bugs).
4. Real `http://localhost:<port>` URLs keep their origin. The page sees the same origin as a desktop browser would.
5. Each view gets a random per-view token of 32 bytes (proposed), sent as `Proxy-Authorization`. It binds an app's browser view to its instance `iid`, and a user-opened browser pane (`+` Browser, terminal URL hover) to the deck's device principal.
6. A `CONNECT` without a valid token is refused. TBD: HTTP status of a refusal?
7. The `CONNECT` host must be worker loopback: `127.0.0.1`, `::1`, or `localhost`, which resolves to those only. Any other host is refused.
8. Each accepted `CONNECT` opens one tunnel stream with the view's `iid` as principal (16-tunnel.md › Wire).
9. TBD: confirm with an on-device spike that the WebKit network process reaches an in-app loopback listener, and that `proxyConfigurations` with `Proxy-Authorization` works as described.

## App browser

`View::browser(port, path)` (18-capabilities.md › Host views) always goes through `DeckProxy`, on every deck.

| `Port` | Resolves to | Worker allows the tunnel when |
|---|---|---|
| `Named("web")` | The port allocated for `[ports.web]` of the instance (D61) | The port is declared by that `iid` |
| `Detected` | The one listener of the instance's process tree | The tree has exactly one listener; otherwise `Detected` fails |
| `Fwd(p)` | Loopback port `p` of the project | The `iid` holds `dev.lattice.deck.ports` `forward` (../caps/deck-ports.md) |

1. TBD: how a `{secret.<name>}` in `path` reaches the deck host. Candidate: a worker → deck call scoped to the viewing `iid`, never in state (18-capabilities.md › Host views, rule 3). The viewer never sees the value.
1a. A user-opened browser pane may reach any worker loopback port under the device principal (16-tunnel.md › Principals).
2. TBD: macOS 14 is the floor of `proxyConfigurations`. The deck targets macOS 14+ already; is a hidden `DeckTcp` fallback ever needed on desktop?

## iOS

iOS cannot keep a listening socket in the background. A suspended app loses it, and the OS may reclaim it even after resume (Apple TN2277).

1. The deck keeps its iOS 15+ minimum (05-deck.md › Targets). `DeckProxy`, and so the in-app browser for forwarded ports, needs iOS 17+.
2. On iOS 15 and 16 the in-app browser for forwarded ports is unavailable. TBD: what does the UI show there (design-change.md)?
3. Every deck listener on iOS is foreground-only. When the deck returns to the foreground, it binds its listeners again.
4. `WKURLSchemeHandler` is rejected for dev servers. It cannot handle `http` or `https`, and a custom scheme is a non-secure context (mixed content, CORS).
5. `WKURLSchemeHandler` stays fine for the read-only `lattice-fs://` file preview (specs/06-files-extensions.md › Previews).

### Later: Network Extension packet tunnel

For other apps on the device, and for background use: an app extension with `NEPacketTunnelProvider`.

1. It needs a paid developer account; free provisioning cannot sign it.
2. Its memory limit is undocumented. Reports say 15–50 MiB. Design for 15 MiB.
3. The extension is a separate process. It holds its own QUIC connection to the worker.
4. TBD: does the extension get its own NodeId, or share the deck key through an app-group keychain?
5. TBD: does a sideloaded build (05-deck.md › Targets) support the extension?
6. Rejected: `NEAppProxyProvider` and DNS proxy. They deploy only on managed or supervised devices (TN3134).

## Invariants

Checks per [.rules/verification.md](../../.rules/verification.md). All planned.

1. A `CONNECT` without a valid per-view token is refused. Check: test `an_unauthenticated_connect_is_refused`.
2. A `CONNECT` to a host other than worker loopback is refused. Check: test `a_connect_to_a_non_loopback_host_is_refused`.
3. A view's tunnel carries the `iid` of that view, never another's. Check: test `a_proxy_token_binds_one_iid`.
4. Two browser views share no cookies. Check: test `browser_views_share_no_cookies`.
5. `DeckProxy` binds loopback only. Check: test `deck_proxy_binds_loopback_only`.
