use crate::identity::{ALPN, QuicIdentity, transport_config};
use ed25519_dalek::{Signature, VerifyingKey};
use lattice_link_contract::NodeId;
use lattice_reliable_contract::ReliableError;
use quinn_proto::crypto::rustls::{QuicClientConfig, QuicServerConfig};
use quinn_proto::rustls;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, SubjectPublicKeyInfoDer, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::sign::{CertifiedKey, Signer, SigningKey};
use rustls::{
    CertificateError, DigitallySignedStruct, DistinguishedName, Error as TlsError,
    SignatureAlgorithm, SignatureScheme,
};
use std::sync::Arc;

const ED25519_SPKI_PREFIX: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];

/// DER SubjectPublicKeyInfo for an ed25519 node id.
pub(crate) fn spki(id: NodeId) -> Vec<u8> {
    let mut der = Vec::with_capacity(ED25519_SPKI_PREFIX.len() + 32);
    der.extend_from_slice(&ED25519_SPKI_PREFIX);
    der.extend_from_slice(id.as_ref());
    der
}

/// Parses a raw ed25519 public key in SubjectPublicKeyInfo form.
pub(crate) fn node_id_from_spki(der: &[u8]) -> Option<NodeId> {
    let (prefix, key) = der.split_first_chunk::<12>()?;
    if *prefix != ED25519_SPKI_PREFIX {
        return None;
    }
    let key = <[u8; 32]>::try_from(key).ok()?;
    VerifyingKey::from_bytes(&key).ok()?;
    Some(NodeId::from_bytes(key))
}

/// TLS identity material for configs. The secret remains behind the signing closure.
#[derive(Debug, Clone)]
pub(crate) struct TlsIdentity {
    certified: Arc<CertifiedKey>,
}

impl TlsIdentity {
    pub(crate) fn new(identity: QuicIdentity) -> Self {
        let cert = CertificateDer::from(spki(identity.node()));
        let signer = Arc::new(NodeSigningKey(identity));
        Self {
            certified: Arc::new(CertifiedKey::new(vec![cert], signer)),
        }
    }

    pub(crate) fn server_config(&self) -> Result<quinn_proto::ServerConfig, ReliableError> {
        let mut tls = rustls::ServerConfig::builder_with_provider(provider())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(tls_err)?
            .with_client_cert_verifier(Arc::new(AnyNodeClient))
            .with_cert_resolver(Arc::new(
                rustls::server::AlwaysResolvesServerRawPublicKeys::new(self.certified.clone()),
            ));
        tls.alpn_protocols = vec![ALPN.to_vec()];
        let crypto = QuicServerConfig::try_from(tls)
            .map_err(|error| ReliableError::Io(error.to_string()))?;
        let mut config = quinn_proto::ServerConfig::with_crypto(Arc::new(crypto));
        config.transport_config(transport_config()?);
        config.migration(false);
        Ok(config)
    }

    pub(crate) fn client_config(
        &self,
        expected: NodeId,
    ) -> Result<quinn_proto::ClientConfig, ReliableError> {
        let mut tls = rustls::ClientConfig::builder_with_provider(provider())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(tls_err)?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(PinnedServer { expected }))
            .with_client_cert_resolver(Arc::new(
                rustls::client::AlwaysResolvesClientRawPublicKeys::new(self.certified.clone()),
            ));
        tls.alpn_protocols = vec![ALPN.to_vec()];
        tls.enable_sni = false;
        let crypto = QuicClientConfig::try_from(tls)
            .map_err(|error| ReliableError::Io(error.to_string()))?;
        let mut config = quinn_proto::ClientConfig::new(Arc::new(crypto));
        config.transport_config(transport_config()?);
        Ok(config)
    }
}

#[allow(deprecated)]
fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

fn tls_err(error: TlsError) -> ReliableError {
    ReliableError::Io(error.to_string())
}

fn verify_ed25519(
    message: &[u8],
    cert: &CertificateDer<'_>,
    dss: &DigitallySignedStruct,
) -> Result<HandshakeSignatureValid, TlsError> {
    let bad = || TlsError::InvalidCertificate(CertificateError::BadSignature);
    if dss.scheme != SignatureScheme::ED25519 {
        return Err(bad());
    }
    let id = node_id_from_spki(cert)
        .ok_or(TlsError::InvalidCertificate(CertificateError::BadEncoding))?;
    let key = VerifyingKey::from_bytes(id.as_ref().first_chunk::<32>().ok_or_else(bad)?)
        .map_err(|_| bad())?;
    let signature = Signature::from_slice(dss.signature()).map_err(|_| bad())?;
    key.verify_strict(message, &signature).map_err(|_| bad())?;
    Ok(HandshakeSignatureValid::assertion())
}

fn tls12_refused() -> TlsError {
    TlsError::General("TLS 1.2 is not supported".into())
}

#[derive(Debug)]
struct PinnedServer {
    expected: NodeId,
}

impl ServerCertVerifier for PinnedServer {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        let id = intermediates
            .is_empty()
            .then(|| node_id_from_spki(end_entity))
            .flatten()
            .ok_or(TlsError::InvalidCertificate(CertificateError::BadEncoding))?;
        if id == self.expected {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(TlsError::InvalidCertificate(
                CertificateError::ApplicationVerificationFailure,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        Err(tls12_refused())
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_ed25519(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}

#[derive(Debug)]
struct AnyNodeClient;

impl ClientCertVerifier for AnyNodeClient {
    fn client_auth_mandatory(&self) -> bool {
        true
    }

    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, TlsError> {
        match (intermediates.is_empty(), node_id_from_spki(end_entity)) {
            (true, Some(_)) => Ok(ClientCertVerified::assertion()),
            _ => Err(TlsError::InvalidCertificate(CertificateError::BadEncoding)),
        }
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        Err(tls12_refused())
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_ed25519(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}

#[derive(Debug)]
struct NodeSigningKey(QuicIdentity);

impl SigningKey for NodeSigningKey {
    fn choose_scheme(&self, offered: &[SignatureScheme]) -> Option<Box<dyn Signer>> {
        offered
            .contains(&SignatureScheme::ED25519)
            .then(|| Box::new(NodeSigner(self.0.clone())) as Box<dyn Signer>)
    }

    fn public_key(&self) -> Option<SubjectPublicKeyInfoDer<'_>> {
        Some(SubjectPublicKeyInfoDer::from(spki(self.0.node())))
    }

    fn algorithm(&self) -> SignatureAlgorithm {
        SignatureAlgorithm::ED25519
    }
}

#[derive(Debug)]
struct NodeSigner(QuicIdentity);

impl Signer for NodeSigner {
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, TlsError> {
        Ok(self.0.sign(message).to_vec())
    }

    fn scheme(&self) -> SignatureScheme {
        SignatureScheme::ED25519
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer as _, SigningKey};

    fn identity(seed: u8) -> QuicIdentity {
        let key = SigningKey::from_bytes(&[seed; 32]);
        let node = NodeId::from_bytes(key.verifying_key().to_bytes());
        QuicIdentity::new(node, Arc::new(move |msg| key.sign(msg).to_bytes()))
    }

    #[test]
    fn spki_roundtrips_only_valid_ed25519_keys() {
        let id = identity(3).node();
        assert_eq!(node_id_from_spki(&spki(id)), Some(id), "case=roundtrip");
        assert_eq!(node_id_from_spki(&[]), None, "case=empty");
        let mut wrong = spki(id);
        wrong[0] ^= 1;
        assert_eq!(node_id_from_spki(&wrong), None, "case=wrong_prefix");
    }

    #[test]
    fn configs_use_exact_alpn() {
        let tls = TlsIdentity::new(identity(4));
        assert!(tls.server_config().is_ok(), "case=server");
        assert!(tls.client_config(identity(5).node()).is_ok(), "case=client");
    }
}
