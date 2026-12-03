//! The link's crypto (15-link.md › Crypto crate): the `CryptoResolver` that gives `snow` only
//! what `Noise_IK_25519_ChaChaPoly_BLAKE2s` needs, and WireGuard's keyed hashes and cookie
//! sealing, which Noise does not define (16-link-handshake.md, rules 5, 9, 10, 12).

use super::entropy::Draw;
use blake2::digest::consts::U16;
use blake2::digest::{Digest, FixedOutput as _, KeyInit as _, Update as _};
use blake2::{Blake2s256, Blake2sMac};
use chacha20poly1305::aead::AeadInPlace as _;
use chacha20poly1305::{ChaCha20Poly1305, XChaCha20Poly1305};
use curve25519_dalek::montgomery::MontgomeryPoint;
use snow::Error;
use snow::params::{CipherChoice, DHChoice, HashChoice};
use snow::resolvers::CryptoResolver;
use snow::types::{Cipher, Dh, Hash, Random};
use subtle::ConstantTimeEq as _;
use zeroize::{Zeroize as _, Zeroizing};

/// Bytes of an AEAD tag.
const TAG_LEN: usize = 16;

/// Key labels of WireGuard (rules 9, 10).
const MAC1_LABEL: &[u8] = b"mac1----";
const COOKIE_LABEL: &[u8] = b"cookie--";

/// Gives `snow` our X25519, ChaChaPoly and BLAKE2s, and the randomness of one handshake.
pub(super) struct Resolver {
    draw: Draw,
}

impl Resolver {
    /// A resolver whose `Random` is `draw`: the OS in production, a seed in tests.
    pub(super) fn new(draw: Draw) -> Self {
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
/// (RFC 7748; 16-link-handshake.md, rule 2).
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
        if let Some(secret) = privkey.first_chunk::<32>().copied() {
            *self.secret = secret;
            self.public = MontgomeryPoint::mul_base_clamped(secret).to_bytes();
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

    /// Rule 5: a result that is all zero (a small-order public key) aborts the handshake.
    /// `snow` passes its whole key buffer: the key is its first 32 bytes.
    fn dh(&self, pubkey: &[u8], out: &mut [u8]) -> Result<(), Error> {
        let public = *pubkey.first_chunk::<32>().ok_or(Error::Dh)?;
        let shared = Zeroizing::new(MontgomeryPoint(public).mul_clamped(*self.secret).to_bytes());
        if bool::from(shared.ct_eq(&[0; 32])) {
            return Err(Error::Dh);
        }
        out.get_mut(..32)
            .ok_or(Error::Dh)?
            .copy_from_slice(shared.as_slice());
        Ok(())
    }
}

/// ChaCha20-Poly1305 with Noise's nonce: 32 zero bits, then the counter as a 64-bit
/// little-endian integer (rule 12).
#[derive(Default)]
struct ChaChaPoly {
    key: Zeroizing<[u8; 32]>,
}

/// The 96-bit AEAD nonce of `counter` (rule 12).
pub(super) fn noise_nonce(counter: u64) -> [u8; 12] {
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

/// BLAKE2s-256 of `label || data`: the `mac1` and cookie keys (rules 9, 10).
fn labelled(label: &[u8], data: &[u8; 32]) -> [u8; 32] {
    let mut hash = Blake2s256::new();
    Digest::update(&mut hash, label);
    Digest::update(&mut hash, data);
    hash.finalize().into()
}

/// The `mac1` key of a message to `receiver` (rule 9).
pub(super) fn mac1_key(receiver: &[u8; 32]) -> [u8; 32] {
    labelled(MAC1_LABEL, receiver)
}

/// Keyed BLAKE2s-128 (`mac1`, `mac2`, the cookie; rules 9, 10). The key is 16 or 32 bytes.
pub(super) fn mac(key: &[u8], parts: &[&[u8]]) -> [u8; 16] {
    let Ok(mut mac) = Blake2sMac::<U16>::new_from_slice(key) else {
        // Never: every key here is 16 or 32 bytes, both valid BLAKE2s key lengths.
        return [0; 16];
    };
    for part in parts {
        mac.update(part);
    }
    mac.finalize_fixed().into()
}

/// Whether two macs are equal, in constant time.
pub(super) fn mac_eq(a: &[u8; 16], b: &[u8; 16]) -> bool {
    a.ct_eq(b).into()
}

/// Seals a cookie for the `COOKIE_REPLY` of `sender`, the responder (rule 10).
pub(super) fn seal_cookie(
    sender: &[u8; 32],
    nonce: &[u8; 24],
    mac1: &[u8; 16],
    cookie: &[u8; 16],
) -> Option<[u8; 32]> {
    let key = Zeroizing::new(labelled(COOKIE_LABEL, sender));
    let mut body = *cookie;
    let cipher = XChaCha20Poly1305::new(key.as_slice().into());
    let tag = cipher
        .encrypt_in_place_detached(nonce.into(), mac1, &mut body)
        .ok()?;
    let mut out = [0; 32];
    let (head, tail) = out.split_at_mut(16);
    head.copy_from_slice(&body);
    tail.copy_from_slice(&tag);
    Some(out)
}

/// Opens the cookie of a `COOKIE_REPLY` from `sender` that answers our `mac1` (rule 10).
pub(super) fn open_cookie(
    sender: &[u8; 32],
    nonce: &[u8; 24],
    mac1: &[u8; 16],
    sealed: &[u8; 32],
) -> Option<[u8; 16]> {
    let key = Zeroizing::new(labelled(COOKIE_LABEL, sender));
    let (body, tag) = sealed.split_first_chunk::<16>()?;
    let mut body = *body;
    let cipher = XChaCha20Poly1305::new(key.as_slice().into());
    cipher
        .decrypt_in_place_detached(nonce.into(), mac1, &mut body, tag.into())
        .ok()?;
    Some(body)
}

#[cfg(test)]
mod tests;
