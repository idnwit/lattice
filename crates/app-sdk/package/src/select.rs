//! Version selection of PP-17 through PP-19.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use crate::id::PackageId;
use crate::manifest::Manifest;

/// Selects at most one package per application id (PP-17).
///
/// The higher manifest version wins by semantic-version precedence; among
/// equal versions the lexicographically greater package identifier wins
/// (PP-19). The result is independent of candidate order.
pub fn select<'a, I>(candidates: I) -> BTreeMap<&'a str, PackageId>
where
    I: IntoIterator<Item = (PackageId, &'a Manifest)>,
{
    let mut selected: BTreeMap<&'a str, (PackageId, &'a Manifest)> = BTreeMap::new();
    for (id, manifest) in candidates {
        let wins = selected
            .get(manifest.id())
            .is_none_or(|current| beats((id, manifest), *current));
        if wins {
            selected.insert(manifest.id(), (id, manifest));
        }
    }
    selected
        .into_iter()
        .map(|(app, (id, _))| (app, id))
        .collect()
}

fn beats(challenger: (PackageId, &Manifest), current: (PackageId, &Manifest)) -> bool {
    match challenger.1.version().cmp_precedence(current.1.version()) {
        Ordering::Greater => true,
        Ordering::Less => false,
        Ordering::Equal => challenger.0 > current.0,
    }
}
