//! The sans-IO worker provisioning core: desired inventory, missing-package
//! fetch plan, verified install, and `pkg.get` serving.

use std::collections::{BTreeSet, VecDeque};
use std::time::Instant;

use lattice_app_package::{
    GetRequest, GetResponse, InventoryRequest, InventoryResponse, PKG_FETCH_DEADLINE, PackageId,
    PkgError,
};
use lattice_link_contract::NodeId;
use lattice_package_cache::{CacheError, Installed, PackageCache, PackageStore};

use crate::error::FetchError;

/// One `pkg.get` the worker asks its caller to send (PP-45).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fetch {
    source: NodeId,
    id: PackageId,
    serial: u64,
}

impl Fetch {
    /// The deck whose inventory is desired: the callee of the `pkg.get`.
    pub const fn source(&self) -> NodeId {
        self.source
    }

    /// The missing package to request.
    pub const fn id(&self) -> PackageId {
        self.id
    }
}

/// What one fetch result did to the cache.
#[derive(Debug)]
pub enum FetchOutcome {
    /// The bytes passed every check and are cached, or were already.
    Installed(Installed),
    /// The cache refused the bytes and is unchanged (PP-14, PP-41, PP-42).
    Refused(CacheError),
    /// The call produced no bytes; the package stays unavailable (PP-10).
    Failed(FetchError),
    /// A newer inventory dropped the package; nothing is installed (PP-45).
    Stale,
}

/// The one fetch in flight.
#[derive(Clone, Copy, Debug)]
struct InFlight {
    fetch: Fetch,
    deadline: Instant,
    /// A newer inventory offered the package again while in flight
    /// (PKR-18).
    reoffered: bool,
}

/// The worker side of package provisioning, driven by one owner.
///
/// Inputs are inventory offers, `pkg.get` requests, and fetch results;
/// outputs are method responses and [`Fetch`] actions. It owns the cache
/// and holds no socket, task, clock, or lock. At most one fetch is in
/// flight, which bounds received package bytes to one package.
#[derive(Debug)]
pub struct WorkerPackages<S> {
    cache: PackageCache<S>,
    source: Option<NodeId>,
    desired: BTreeSet<PackageId>,
    selected: BTreeSet<PackageId>,
    queue: VecDeque<PackageId>,
    in_flight: Option<InFlight>,
    serial: u64,
}

impl<S: PackageStore> WorkerPackages<S> {
    /// A core over an opened cache, with no desired inventory yet.
    pub const fn new(cache: PackageCache<S>) -> Self {
        Self {
            cache,
            source: None,
            desired: BTreeSet::new(),
            selected: BTreeSet::new(),
            queue: VecDeque::new(),
            in_flight: None,
            serial: 0,
        }
    }

    /// Answers one `pkg.inventory` offered by `source`.
    ///
    /// An accepted inventory replaces the desired inventory (PP-12, PP-44)
    /// and replans the fetch queue to its missing packages only (PP-13).
    /// A rejected one changes nothing (PKR-16).
    pub fn inventory(&mut self, source: NodeId, request: &InventoryRequest) -> InventoryResponse {
        let offered = match request.validate() {
            Ok(offered) => offered,
            Err(error) => return InventoryResponse::Error(error),
        };
        // `missing` refuses only with the packages bound: `cache_full`.
        let Ok(missing) = self.cache.missing(&offered) else {
            return InventoryResponse::Error(PkgError::CacheFull);
        };
        self.source = Some(source);
        self.desired = offered.into_iter().collect();
        if let Some(flight) = &mut self.in_flight {
            flight.reoffered = missing.contains(&flight.fetch.id);
        }
        let in_flight = self.in_flight.map(|flight| flight.fetch.id);
        self.queue = missing
            .into_iter()
            .filter(|id| in_flight != Some(*id))
            .collect();
        InventoryResponse::Ok
    }

    /// Answers one `pkg.get` from a deck.
    ///
    /// Serves only a cached package that is desired or selected (PP-50,
    /// PKR-11), and never changes the desired inventory (PP-24).
    pub fn get(&mut self, request: &GetRequest) -> GetResponse {
        let id = match request.validate() {
            Ok(id) => id,
            Err(error) => return GetResponse::Error(error),
        };
        if !self.desired.contains(&id) && !self.selected.contains(&id) {
            return GetResponse::Error(PkgError::UnknownPackage);
        }
        // A read failure drops the package from the cache index (PP-57);
        // either way the worker holds no servable bytes.
        match self.cache.read(&id) {
            Ok(Some(bytes)) => GetResponse::Ok(bytes),
            Ok(None) | Err(_) => GetResponse::Error(PkgError::UnknownPackage),
        }
    }

    /// The next `pkg.get` to send at `now`, when none is in flight; it
    /// fails at `now + PKG_FETCH_DEADLINE` (PKR-17).
    pub fn next_fetch(&mut self, now: Instant) -> Option<Fetch> {
        if self.in_flight.is_some() {
            return None;
        }
        let source = self.source?;
        let id = self.queue.pop_front()?;
        self.serial = self.serial.wrapping_add(1);
        let fetch = Fetch {
            source,
            id,
            serial: self.serial,
        };
        self.in_flight = Some(InFlight {
            fetch,
            deadline: now.checked_add(PKG_FETCH_DEADLINE).unwrap_or(now),
            reoffered: false,
        });
        Some(fetch)
    }

    /// When the fetch in flight fails unanswered (PKR-17).
    pub fn deadline(&self) -> Option<Instant> {
        self.in_flight.map(|flight| flight.deadline)
    }

    /// Fails the fetch in flight when its deadline passed at `now`, so the
    /// next missing package proceeds (PKR-17).
    pub fn expire(&mut self, now: Instant) -> Option<(PackageId, FetchOutcome)> {
        let flight = self.in_flight.filter(|flight| flight.deadline <= now)?;
        self.in_flight = None;
        self.requeue(flight);
        Some((flight.fetch.id, FetchOutcome::Failed(FetchError::Deadline)))
    }

    /// Feeds the result of `fetch`.
    ///
    /// Only the result of the fetch in flight frees its slot; a late result
    /// of an expired fetch never frees the next one. Bytes install only
    /// while the package is still desired (PP-45), and only through the
    /// cache's verified install (PP-14).
    pub fn fetched(&mut self, fetch: Fetch, result: Result<Vec<u8>, FetchError>) -> FetchOutcome {
        let id = fetch.id;
        let current = self
            .in_flight
            .filter(|flight| flight.fetch.serial == fetch.serial);
        if current.is_some() {
            self.in_flight = None;
        }
        if !self.desired.contains(&id) {
            return FetchOutcome::Stale;
        }
        match result {
            Ok(bytes) => match self.cache.install(&id, &bytes) {
                Ok(installed) => FetchOutcome::Installed(installed),
                Err(error) => FetchOutcome::Refused(error),
            },
            Err(error) => {
                if let Some(flight) = current {
                    self.requeue(flight);
                }
                FetchOutcome::Failed(error)
            }
        }
    }

    /// Queues a failed fetch again when a newer inventory re-offered its
    /// package and still desires it (PKR-18).
    fn requeue(&mut self, flight: InFlight) {
        let id = flight.fetch.id;
        if flight.reoffered && self.desired.contains(&id) && !self.queue.contains(&id) {
            self.queue.push_front(id);
        }
    }

    /// Replaces the set of selected packages the worker also serves
    /// (PP-50). Selection itself belongs to the reconciler.
    pub fn set_selected(&mut self, selected: BTreeSet<PackageId>) {
        self.selected = selected;
    }

    /// The desired inventory of the latest accepted offer.
    pub const fn desired(&self) -> &BTreeSet<PackageId> {
        &self.desired
    }

    /// Whether a fetch for `id` is queued or in flight.
    pub fn fetch_pending(&self, id: &PackageId) -> bool {
        self.in_flight.is_some_and(|flight| flight.fetch.id == *id) || self.queue.contains(id)
    }

    /// The deck whose inventory is desired.
    pub const fn source(&self) -> Option<NodeId> {
        self.source
    }

    /// The package cache.
    pub const fn cache(&self) -> &PackageCache<S> {
        &self.cache
    }

    /// Reads one cached package, for the reconciler that wires it.
    ///
    /// Unlike [`Self::get`], this never checks the desired or selected set.
    /// A read failure drops the package from the cache index (PP-57).
    ///
    /// # Errors
    ///
    /// The cache read failure.
    pub fn read(&mut self, id: &PackageId) -> Result<Option<Vec<u8>>, CacheError> {
        self.cache.read(id)
    }

    /// Closes the core and returns its cache.
    pub fn into_cache(self) -> PackageCache<S> {
        self.cache
    }
}
