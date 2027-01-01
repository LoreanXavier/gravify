//! What follows from the token of the Jam, and the key by which guests know their host again.
use ring::{aead, hkdf, rand, signature};
use ring::{rand::SecureRandom, signature::KeyPair};

/// 32 bytes from nowhere.
pub(crate) fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    rand::SystemRandom::new().fill(&mut bytes).expect("the system gives random numbers");
    bytes
}

struct Len(usize);
impl hkdf::KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}

/// Everything that both sides can work out from the token. The token itself is not kept.
#[derive(Clone)]
pub(crate) struct Keys {
    /// Seed of the key that signs in the meeting place, and so the place itself.
    pub place: [u8; 32],
    pub record: [u8; 32],
    pub channel: [u8; 32],
}

impl Keys {
    pub fn new(token: &str) -> Self {
        let root = hkdf::Salt::new(hkdf::HKDF_SHA256, b"gravify together 1").extract(token.as_bytes());
        let key = |name: &[u8]| {
            let mut out = [0; 32];
            root.expand(&[name], Len(32)).and_then(|okm| okm.fill(&mut out)).expect("32 bytes are allowed");
            out
        };
        Self { place: key(b"meeting"), record: key(b"record"), channel: key(b"channel") }
    }
}

pub(crate) fn cipher(key: &[u8; 32]) -> aead::LessSafeKey {
    aead::LessSafeKey::new(aead::UnboundKey::new(&aead::CHACHA20_POLY1305, key).expect("the key has 32 bytes"))
}

/// The key by which guests know their host again. New for each Jam, so that nobody can tell two Jams of one host by it.
pub struct Identity(signature::Ed25519KeyPair);

impl Identity {
    pub fn random() -> Self {
        Self::new(&random())
    }

    /// For tests, which want to know who they are.
    pub fn new(secret: &[u8; 32]) -> Self {
        Self(signature::Ed25519KeyPair::from_seed_unchecked(secret).expect("the seed has 32 bytes"))
    }

    pub(crate) fn key(&self) -> [u8; 32] {
        self.0.public_key().as_ref().try_into().expect("a public key has 32 bytes")
    }

    pub(crate) fn sign(&self, what: &[u8]) -> [u8; 64] {
        self.0.sign(what).as_ref().try_into().expect("a signature has 64 bytes")
    }
}

pub(crate) fn signed(key: &[u8; 32], what: &[u8], signature: &[u8]) -> bool {
    signature::UnparsedPublicKey::new(&signature::ED25519, key).verify(what, signature).is_ok()
}
