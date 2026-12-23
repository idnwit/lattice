//! Registrations, their tag and address indexes, clients, and the expiry queue.
//!
//! Every lifetime has one entry in a time-ordered queue, so a datagram costs a
//! few map operations and expiry touches only what is due.

use super::{ClientStatus, RelayRefusal, WorkerStatus};
use crate::types::{RelayPeerId, RelayServerConfig, WorkerTag, worker_tag};
use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Item<P> {
    Worker(P),
    Client(P, SocketAddr),
}

#[derive(Debug)]
struct Client {
    expires_at: Duration,
    sent: u64,
    received: u64,
}

#[derive(Debug)]
struct Worker {
    address: SocketAddr,
    expires_at: Duration,
    sent: u64,
    received: u64,
    clients: BTreeMap<SocketAddr, Client>,
}

#[derive(Debug)]
pub(super) struct Table<P> {
    workers: BTreeMap<P, Worker>,
    tags: BTreeMap<WorkerTag, P>,
    addresses: BTreeMap<SocketAddr, P>,
    per_ip: BTreeMap<IpAddr, usize>,
    due: BTreeSet<(Duration, Item<P>)>,
}

impl<P> Default for Table<P> {
    fn default() -> Self {
        Self {
            workers: BTreeMap::new(),
            tags: BTreeMap::new(),
            addresses: BTreeMap::new(),
            per_ip: BTreeMap::new(),
            due: BTreeSet::new(),
        }
    }
}

impl<P: RelayPeerId> Table<P> {
    pub(super) fn len(&self) -> usize {
        self.workers.len()
    }

    pub(super) fn next_deadline(&self) -> Option<Duration> {
        self.due.first().map(|(at, _)| *at)
    }

    pub(super) fn expire(&mut self, now: Duration) {
        while self.due.first().is_some_and(|(at, _)| *at <= now) {
            match self.due.pop_first() {
                Some((_, Item::Worker(peer))) => self.remove(&peer),
                Some((_, Item::Client(peer, address))) => {
                    if let Some(worker) = self.workers.get_mut(&peer) {
                        worker.clients.remove(&address);
                    }
                }
                None => {}
            }
        }
    }

    /// Installs or renews `peer` at `address`; a live worker is never
    /// displaced by a bound or by another peer's equal tag (CX-77).
    pub(super) fn register(
        &mut self,
        peer: &P,
        address: SocketAddr,
        now: Duration,
        config: &RelayServerConfig,
    ) -> Result<(), RelayRefusal> {
        let expires_at = now.saturating_add(config.registration_ttl);
        let known = self.workers.get(peer).map(|worker| worker.address);
        let tag = worker_tag(peer.as_ref());
        if known.is_none() && self.tags.contains_key(&tag) {
            return Err(RelayRefusal::TagTaken);
        }
        // The address is proven by the nonce, so whoever held it is gone.
        if let Some(other) = self.addresses.get(&address).cloned()
            && other != *peer
        {
            self.remove(&other);
        }
        let new_ip = known.is_none_or(|old| old.ip() != address.ip());
        if new_ip
            && self.per_ip.get(&address.ip()).copied().unwrap_or(0)
                >= config.max_registrations_per_ip
        {
            return Err(RelayRefusal::PerIp);
        }
        if known.is_none() && self.workers.len() >= config.max_registrations {
            return Err(RelayRefusal::Total);
        }
        if let Some(old) = known {
            self.forget_address(old);
        }
        self.addresses.insert(address, peer.clone());
        let count = self.per_ip.entry(address.ip()).or_default();
        *count = count.saturating_add(1);
        self.tags.insert(tag, peer.clone());
        let worker = self.workers.entry(peer.clone()).or_insert_with(|| Worker {
            address,
            expires_at,
            sent: 0,
            received: 0,
            clients: BTreeMap::new(),
        });
        self.due
            .remove(&(worker.expires_at, Item::Worker(peer.clone())));
        worker.address = address;
        worker.expires_at = expires_at;
        self.due.insert((expires_at, Item::Worker(peer.clone())));
        Ok(())
    }

    /// Remembers the client and returns the worker address to forward to
    /// (CX-13). Only these datagrams extend the flow (CX-73).
    pub(super) fn client_datagram(
        &mut self,
        source: SocketAddr,
        tag: WorkerTag,
        now: Duration,
        config: &RelayServerConfig,
    ) -> Option<SocketAddr> {
        let peer = self.tags.get(&tag)?.clone();
        let worker = self.workers.get_mut(&peer)?;
        // A worker naming itself would get a longer datagram back (I-RL-3).
        if worker.address == source {
            return None;
        }
        if !worker.clients.contains_key(&source) && worker.clients.len() >= config.max_clients {
            // CX-76: the client that was silent longest gives way.
            let oldest = worker
                .clients
                .iter()
                .min_by_key(|(_, client)| client.expires_at)
                .map(|(address, client)| (*address, client.expires_at));
            let (address, expires_at) = oldest?;
            worker.clients.remove(&address);
            self.due
                .remove(&(expires_at, Item::Client(peer.clone(), address)));
        }
        let expires_at = now.saturating_add(config.flow_ttl);
        let client = worker.clients.entry(source).or_insert(Client {
            expires_at,
            sent: 0,
            received: 0,
        });
        self.due
            .remove(&(client.expires_at, Item::Client(peer.clone(), source)));
        client.expires_at = expires_at;
        client.sent = client.sent.saturating_add(1);
        worker.received = worker.received.saturating_add(1);
        self.due.insert((expires_at, Item::Client(peer, source)));
        Some(worker.address)
    }

    /// The tag to forward under, when `source` is a registered worker and
    /// `client` is one it remembers (CX-73).
    pub(super) fn worker_datagram(
        &mut self,
        source: SocketAddr,
        client: SocketAddr,
    ) -> Option<WorkerTag> {
        let peer = self.addresses.get(&source)?;
        let worker = self.workers.get_mut(peer)?;
        let entry = worker.clients.get_mut(&client)?;
        entry.received = entry.received.saturating_add(1);
        worker.sent = worker.sent.saturating_add(1);
        Some(worker_tag(peer.as_ref()))
    }

    pub(super) fn snapshot(&self) -> Vec<WorkerStatus<P>> {
        self.workers
            .iter()
            .map(|(peer, worker)| WorkerStatus {
                peer: peer.clone(),
                address: worker.address,
                sent: worker.sent,
                received: worker.received,
                clients: worker
                    .clients
                    .iter()
                    .map(|(address, client)| ClientStatus {
                        address: *address,
                        sent: client.sent,
                        received: client.received,
                    })
                    .collect(),
            })
            .collect()
    }

    fn forget_address(&mut self, address: SocketAddr) {
        self.addresses.remove(&address);
        if let Some(count) = self.per_ip.get_mut(&address.ip()) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                self.per_ip.remove(&address.ip());
            }
        }
    }

    fn remove(&mut self, peer: &P) {
        let Some(worker) = self.workers.remove(peer) else {
            return;
        };
        self.forget_address(worker.address);
        self.tags.remove(&worker_tag(peer.as_ref()));
        self.due
            .remove(&(worker.expires_at, Item::Worker(peer.clone())));
        for (address, client) in worker.clients {
            self.due
                .remove(&(client.expires_at, Item::Client(peer.clone(), address)));
        }
    }
}
