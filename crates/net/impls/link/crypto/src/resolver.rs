use crate::entropy::Draw;
use crate::keys::x25519;
use blake2::Blake2s256;
use blake2::digest::Digest;
use chacha20poly1305::aead::AeadInPlace as _;
use chacha20poly1305::{ChaCha20Poly1305, KeyInit as _};
use snow::Error;
use snow::params::{CipherChoice, DHChoice, HashChoice};
use snow::resolvers::CryptoResolver;
use snow::types::{Cipher, Dh, Hash, Random};
use zeroize::{Zeroize as _, Zeroizing};

/// Bytes of an AEAD tag.
const TAG_LEN: usize = 16;

/// Gives `snow` our X25519, ChaChaPoly and BLAKE2s, and the randomness of one handshake.
pub(crate) struct Resolver {
    draw: Draw,
}

impl Resolver {
    /// A resolver whose `Random` is `draw`: the OS in production, a seed in tests.
    pub(crate) fn new(draw: Draw) -> Self {
        Self { draw }
    }
}

impl CryptoResolver for Resolver {
    fn resolve_rng(&self) -> Option<Box<dyn Random>> {
        Some(Box::new(self.draw.clone()))
    }

    fn resolve_dh(&self, choice: &DHChoice) -> Option<Box<dyn Dh>> {
        matches!(choice, DHChoice::Curve25519).then(|| Box::new(X25519::default()) as Box<dyn Dh>)
    }

    fn resolve_hash(&self, choice: &HashChoice) -> Option<Box<dyn Hash>> {
        matches!(choice, HashChoice::Blake2s)
            .then(|| Box::new(Blake2s(Blake2s256::new())) as Box<dyn Hash>)
    }

    fn resolve_cipher(&self, choice: &CipherChoice) -> Option<Box<dyn Cipher>> {
        matches!(choice, CipherChoice::ChaChaPoly)
            .then(|| Box::new(ChaChaPoly::default()) as Box<dyn Cipher>)
    }
}

impl Random for Draw {
    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), Error> {
        self.fill(dest).then_some(()).ok_or(Error::Rng)
    }
}

/// X25519 on `curve25519-dalek`. The secret is kept unclamped and clamped on every use
/// (RFC 7748; CX-32).
#[derive(Default)]
struct X25519 {
    secret: Zeroizing<[u8; 32]>,
    public: [u8; 32],
}

impl Dh for X25519 {
    fn name(&self) -> &'static str {
        "25519"
    }

    fn pub_len(&self) -> usize {
        32
    }

    fn priv_len(&self) -> usize {
        32
    }

    fn set(&mut self, privkey: &[u8]) {
        // The secret moves straight into the zeroizing field; no unzeroized
        // local copy of the key material is ever held.
        if let Some(secret) = privkey.first_chunk::<32>() {
            use curve25519_dalek::montgomery::MontgomeryPoint;
            self.secret.as_mut_slice().copy_from_slice(secret);
            self.public = MontgomeryPoint::mul_base_clamped(*self.secret).to_bytes();
        }
    }

    fn generate(&mut self, rng: &mut dyn Random) -> Result<(), Error> {
        let mut secret = Zeroizing::new([0; 32]);
        rng.try_fill_bytes(secret.as_mut_slice())?;
        self.set(secret.as_slice());
        Ok(())
    }

    fn pubkey(&self) -> &[u8] {
        &self.public
    }

    fn privkey(&self) -> &[u8] {
        self.secret.as_slice()
    }

    /// CX-45: a result that is all zero (a small-order public key) aborts the handshake.
    /// `snow` passes its whole key buffer: the key is its first 32 bytes.
    fn dh(&self, pubkey: &[u8], out: &mut [u8]) -> Result<(), Error> {
        let public = *pubkey.first_chunk::<32>().ok_or(Error::Dh)?;
        let shared = x25519(&self.secret, &public).ok_or(Error::Dh)?;
        let shared = Zeroizing::new(shared);
        out.get_mut(..32)
            .ok_or(Error::Dh)?
            .copy_from_slice(shared.as_slice());
        Ok(())
    }
}

/// ChaCha20-Poly1305 with Noise's nonce: 32 zero bits, then the counter as a 64-bit
/// little-endian integer.
#[derive(Default)]
struct ChaChaPoly {
    key: Zeroizing<[u8; 32]>,
}

/// The 96-bit AEAD nonce of `counter`.
pub(crate) fn noise_nonce(counter: u64) -> [u8; 12] {
    let mut nonce = [0; 12];
    let (_, low) = nonce.split_at_mut(4);
    low.copy_from_slice(&counter.to_le_bytes());
    nonce
}

impl Cipher for ChaChaPoly {
    fn name(&self) -> &'static str {
        "ChaChaPoly"
    }

    fn set(&mut self, key: &[u8; 32]) {
        *self.key = *key;
    }

    /// Writes `plaintext` sealed and its tag; 0 when `out` is too small (`snow` sizes it).
    fn encrypt(&self, nonce: u64, authtext: &[u8], plaintext: &[u8], out: &mut [u8]) -> usize {
        let n = plaintext.len();
        let Some(total) = n.checked_add(TAG_LEN) else {
            return 0;
        };
        let Some((body, rest)) = out.get_mut(..total).map(|o| o.split_at_mut(n)) else {
            return 0;
        };
        body.copy_from_slice(plaintext);
        let cipher = ChaCha20Poly1305::new(self.key.as_slice().into());
        match cipher.encrypt_in_place_detached(&noise_nonce(nonce).into(), authtext, body) {
            Ok(tag) => {
                rest.copy_from_slice(&tag);
                total
            }
            Err(_) => 0,
        }
    }

    fn decrypt(
        &self,
        nonce: u64,
        authtext: &[u8],
        ciphertext: &[u8],
        out: &mut [u8],
    ) -> Result<usize, Error> {
        let (sealed, tag) = ciphertext
            .split_last_chunk::<TAG_LEN>()
            .ok_or(Error::Decrypt)?;
        let body = out.get_mut(..sealed.len()).ok_or(Error::Decrypt)?;
        body.copy_from_slice(sealed);
        let cipher = ChaCha20Poly1305::new(self.key.as_slice().into());
        cipher
            .decrypt_in_place_detached(&noise_nonce(nonce).into(), authtext, body, tag.into())
            .map_err(|_| {
                body.zeroize();
                Error::Decrypt
            })?;
        Ok(sealed.len())
    }
}

/// BLAKE2s-256 (Noise's `BLAKE2s`).
struct Blake2s(Blake2s256);

impl Hash for Blake2s {
    fn name(&self) -> &'static str {
        "BLAKE2s"
    }

    fn block_len(&self) -> usize {
        64
    }

    fn hash_len(&self) -> usize {
        32
    }

    fn reset(&mut self) {
        self.0 = Blake2s256::new();
    }

    fn input(&mut self, data: &[u8]) {
        Digest::update(&mut self.0, data);
    }

    fn result(&mut self, out: &mut [u8]) {
        let hash = std::mem::replace(&mut self.0, Blake2s256::new()).finalize();
        if let Some(out) = out.get_mut(..32) {
            out.copy_from_slice(&hash);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entropy::Entropy;

    #[test]
    fn the_resolver_resolves_only_the_simple_profile() {
        let resolver = Resolver::new(Draw::new(Entropy::Seeded([1; 32])));
        assert!(resolver.resolve_rng().is_some(), "case=rng");
        assert!(
            resolver.resolve_dh(&DHChoice::Curve25519).is_some(),
            "case=25519"
        );
        assert!(
            resolver.resolve_dh(&DHChoice::Curve448).is_none(),
            "case=448"
        );
        assert!(
            resolver.resolve_hash(&HashChoice::Blake2s).is_some(),
            "case=blake2s"
        );
        assert!(
            resolver.resolve_hash(&HashChoice::SHA256).is_none(),
            "case=sha256"
        );
        assert!(
            resolver.resolve_cipher(&CipherChoice::ChaChaPoly).is_some(),
            "case=chacha"
        );
        assert!(
            resolver.resolve_cipher(&CipherChoice::AESGCM).is_none(),
            "case=aes"
        );
    }

    /// CX-45: X25519 with a small-order public key fails instead of agreeing on zero.
    #[test]
    fn dh_rejects_non_contributory_results() {
        let mut dh = X25519::default();
        dh.set(&[5; 32]);
        let mut out = [0u8; 32];
        assert!(dh.dh(&[0; 32], &mut out).is_err(), "case=zero public");
        let mut peer = X25519::default();
        peer.set(&[6; 32]);
        let honest = peer
            .pubkey()
            .first_chunk::<32>()
            .copied()
            .unwrap_or([0; 32]);
        assert!(dh.dh(&honest, &mut out).is_ok(), "case=honest");
    }
}
