# lattice-package-service

Binding of the `pkg` methods of `docs/specs/app_sdk/12-package-rpc.md` to
the provisioning rules of `docs/specs/app_sdk/12-package-provisioning.md`.
A deck offers its built-in packages through `pkg.inventory`; the worker
records the latest offer as its desired inventory, requests each missing
package back through `pkg.get`, and installs it into its
`lattice-package-cache` only after verification. A deck lacking a viewer
fetches the package from the worker by hash.

## Shape

- [`WorkerPackages`] is the sans-IO worker core. It owns one
  `PackageCache`, the desired inventory, the selected set, and the fetch
  plan; inputs are offers, `pkg.get` requests, and fetch results.
  - [`WorkerPackages::inventory`] validates PKR-4 and PKR-5
    (`invalid_request`), asks the cache for missing packages (`cache_full`,
    PKR-9), then replaces the desired inventory (PP-12, PP-44) and plans
    only missing packages (PP-13). A rejected offer changes nothing
    (PKR-16).
  - [`WorkerPackages::next_fetch`] yields one [`Fetch`] at a time, to the
    deck of the latest offer (PP-45). One fetch in flight bounds received
    package bytes to one package. The caller injects the clock:
    [`WorkerPackages::expire`] fails a fetch unanswered for
    `PKG_FETCH_DEADLINE` so the next one proceeds (PKR-17). Each fetch
    carries a serial, so a late answer never frees its successor's slot.
  - [`WorkerPackages::fetched`] discards bytes of a package the latest
    offer dropped (PP-45) and installs the rest through the cache's
    verified install (PP-14, PP-37, PP-41). A failure leaves the package
    unavailable (PP-10). A package a newer offer re-offered while in
    flight is fetched again (PKR-18); otherwise nothing retries until the
    next offer, because retry timing is an open PKR question.
  - [`WorkerPackages::get`] serves a cached package only when it is
    desired or selected (PP-50), and never changes the desired inventory
    (PP-24). Selection belongs to the reconciler, which sets it through
    [`WorkerPackages::set_selected`].
- [`PackageService`] is the worker's single-owner binding, shaped like
  `lattice-app-service`: [`PackageService::register`] installs both
  methods on the router of one deck connection, handlers reach the owner
  through a bounded queue, [`PackageService::pump`] answers them and
  returns the next [`Fetch`], and [`PackageService::fetch_task`] is the
  future that performs it and queues its result. A fetch task dropped
  early queues [`FetchError::Abandoned`], so a cancelled task never holds
  the slot; the deadline covers a full queue. [`PackageService::ready`]
  also wakes at the deadline and needs a tokio timer. `pump` does
  synchronous cache I/O, so its owner runs where blocking is allowed. The
  `pkg.inventory` handler refuses an over-bound list from its length
  prefix before decoding entries (PKR-19).
- [`DeckPackages`] is the deck side: its built-in packages, the inventory
  it offers, and its `pkg.get` handler.
- [`offer_inventory`] and [`fetch_verified`] are the deck's
  outgoing calls. [`fetch_verified`] runs PKR-12 before a deck uses
  viewer bytes (PP-23, PP-49).

A request that fails canonical decoding resets the call and never answers
a `PkgError` (PKR-8). Every [`FetchError`] has a stable
[`code`](FetchError::code).

## Usage

```rust,no_run
use lattice_app_package::Package;
use lattice_link_contract::NodeId;
use lattice_package_cache::{MemoryStore, PackageCache};
use lattice_package_service::{DeckPackages, PackageService, WorkerPackages, offer_inventory};
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::{MethodRouter, RpcConn};

async fn deck_connects<C: ReliableConn>(
    rpc: &RpcConn<C>,
    built_in: &[Package],
    router: &mut MethodRouter<C::Send>,
) -> Result<(), Box<dyn std::error::Error>>
where
    C::Send: 'static,
{
    let packages = DeckPackages::new(built_in);
    packages.register(router);
    offer_inventory(rpc, &packages.inventory()).await?;
    Ok(())
}

fn worker_accepts<C: ReliableConn>(
    deck: NodeId,
    router: &mut MethodRouter<C::Send>,
) -> Result<PackageService<MemoryStore>, Box<dyn std::error::Error>>
where
    C::Send: 'static,
{
    let (cache, _discarded) = PackageCache::open(MemoryStore::new())?;
    let service = PackageService::new(WorkerPackages::new(cache));
    service.register(router, deck);
    // Owner loop: `service.ready().await`, then `service.pump(now)`; run
    // `service.fetch_task(conn_to_deck, fetch)` for each returned fetch.
    Ok(service)
}
```

## Bounds

The private `PKG_REQUEST_QUEUE_LEN` (16) bounds calls between handlers and
the owner; a full queue backpressures handlers with `send().await`. One
fetch is in flight at a time, so the result queue holds one result. Wire
bounds are the `lattice-app-package` constants.
