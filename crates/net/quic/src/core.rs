//! The sans-IO connection core below `Node`: `NetCore` (registrations, rounds, peer
//! pings, path selection; 10-netcore.md, 13-path-control.md) and the virtual peer
//! addresses (01-transport.md, Paths rules 8–9).

pub(crate) mod netcore;
pub(crate) mod vaddr;
