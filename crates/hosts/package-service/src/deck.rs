//! The deck side of the `pkg` methods: built-in packages offered and served.

use std::collections::BTreeMap;
use std::sync::Arc;

use lattice_app_package::{
    GetRequest, GetResponse, InventoryRequest, METHOD_GET, Package, PackageId, PkgError,
};
use lattice_reliable_contract::ReliableSendStream;
use lattice_rpc::MethodRouter;

use crate::call::{decode_request, encode_response};

/// The deck's built-in packages (PP-22): the inventory it offers and the
/// bytes it serves to `pkg.get`.
///
/// Immutable after construction; handlers share it read-only.
#[derive(Clone, Debug)]
pub struct DeckPackages {
    packages: Arc<BTreeMap<PackageId, Vec<u8>>>,
}

impl DeckPackages {
    /// Embeds `packages`, keyed by the identifier of their canonical bytes.
    pub fn new<'a>(packages: impl IntoIterator<Item = &'a Package>) -> Self {
        let packages = packages
            .into_iter()
            .map(|package| {
                let bytes = package.encode();
                (PackageId::of_bytes(&bytes), bytes)
            })
            .collect();
        Self {
            packages: Arc::new(packages),
        }
    }

    /// The built-in package identifiers, in identifier order.
    pub fn ids(&self) -> Vec<PackageId> {
        self.packages.keys().copied().collect()
    }

    /// The `pkg.inventory` request offering every built-in package (PP-43).
    pub fn inventory(&self) -> InventoryRequest {
        InventoryRequest::of(&self.ids())
    }

    /// Answers one `pkg.get` from the built-in packages.
    ///
    /// The bytes are the canonical encoding of a validated package, so they
    /// hash to the requested id (PKR-11).
    pub fn get(&self, request: &GetRequest) -> GetResponse {
        let id = match request.validate() {
            Ok(id) => id,
            Err(error) => return GetResponse::Error(error),
        };
        self.packages
            .get(&id)
            .map_or(GetResponse::Error(PkgError::UnknownPackage), |bytes| {
                GetResponse::Ok(bytes.clone())
            })
    }

    /// Registers the deck's `pkg.get` handler on `router`.
    pub fn register<S>(&self, router: &mut MethodRouter<S>)
    where
        S: ReliableSendStream + 'static,
    {
        let packages = self.clone();
        router.register_unary(METHOD_GET, move |payload| {
            let answer = decode_request(&payload).map(|request| packages.get(&request));
            async move { answer.map(|response| encode_response(&response)) }
        });
    }
}

#[cfg(test)]
mod tests {
    use lattice_app_package::{
        GetRequest, GetResponse, InstanceMode, Manifest, Package, PackageId, PkgError, Runner,
    };

    use super::DeckPackages;

    fn package() -> Package {
        let manifest = Manifest::try_new(
            "dev.lattice.fixture".to_owned(),
            "0.1.0",
            "lattice:app@1.0.0",
            InstanceMode::Pane,
            Runner::None,
            Vec::new(),
        )
        .expect("valid manifest");
        Package::try_new(manifest, None, b"viewer".to_vec()).expect("valid package")
    }

    #[test]
    fn deck_get_answers_per_pkr_4_9_and_11() {
        let built_in = package();
        let deck = DeckPackages::new([&built_in]);
        assert_eq!(deck.ids(), [built_in.id()], "case=ids");
        assert_eq!(
            deck.inventory().validate(),
            Ok(vec![built_in.id()]),
            "case=inventory"
        );
        let GetResponse::Ok(bytes) = deck.get(&GetRequest::of(&built_in.id())) else {
            panic!("case=served");
        };
        assert_eq!(PackageId::of_bytes(&bytes), built_in.id(), "case=pkr-11");
        let unknown = deck.get(&GetRequest::of(&PackageId::of_bytes(b"other")));
        assert_eq!(
            unknown,
            GetResponse::Error(PkgError::UnknownPackage),
            "case=unknown"
        );
        let invalid = deck.get(&GetRequest { id: "x".to_owned() });
        assert_eq!(
            invalid,
            GetResponse::Error(PkgError::InvalidRequest),
            "case=invalid"
        );
    }
}
