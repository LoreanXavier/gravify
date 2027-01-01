//! `Noise_NNpsk0_25519_ChaChaPoly_SHA256`, revision 34 of the Noise Protocol Framework, built on `ring`.
//! The tests let it talk to `snow`.
use crate::keys::cipher;
use ring::{aead, agreement, digest, hmac, rand};
use std::io;

const NAME: &[u8] = b"Noise_NNpsk0_25519_ChaChaPoly_SHA256";
/// What the seal adds to a text.
pub(crate) const TAG: usize = 16;

pub(crate) fn broken(why: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

fn mac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut c = hmac::Context::with_key(&hmac::Key::new(hmac::HMAC_SHA256, key));
    parts.iter().for_each(|p| c.update(p));
    c.sign().as_ref().try_into().expect("SHA-256 has 32 bytes")
}

/// One direction of a connection.
pub(crate) struct Cipher {
    key: aead::LessSafeKey,
    n: u64,
}

impl Cipher {
    fn new(key: &[u8; 32]) -> Self {
        Self { key: cipher(key), n: 0 }
    }

    fn nonce(&mut self) -> io::Result<aead::Nonce> {
        let mut bytes = [0; 12];
        bytes[4..].copy_from_slice(&self.n.to_le_bytes());
        self.n = self.n.checked_add(1).ok_or_else(|| broken("used up"))?;
        Ok(aead::Nonce::assume_unique_for_key(bytes))
    }

    pub fn seal(&mut self, with: &[u8], text: &mut Vec<u8>) -> io::Result<()> {
        let nonce = self.nonce()?;
        self.key.seal_in_place_append_tag(nonce, aead::Aad::from(with), text).map_err(|_| broken("too long"))
    }

    pub fn open(&mut self, with: &[u8], text: &mut Vec<u8>) -> io::Result<()> {
        let nonce = self.nonce()?;
        let n = self.key.open_in_place(nonce, aead::Aad::from(with), text).map_err(|_| broken("wrong seal"))?.len();
        text.truncate(n);
        Ok(())
    }
}

/// The handshake from the first byte to the two [`Cipher`]s.
pub(crate) struct Handshake {
    chain: [u8; 32],
    hash: [u8; 32],
    cipher: Option<Cipher>,
    mine: Option<agreement::EphemeralPrivateKey>,
    theirs: Option<[u8; 32]>,
}

impl Handshake {
    pub fn new(psk: &[u8; 32], prologue: &[u8]) -> Self {
        let hash = digest::digest(&digest::SHA256, NAME).as_ref().try_into().expect("32 bytes");
        let mut h = Self { chain: hash, hash, cipher: None, mine: None, theirs: None };
        h.mix_hash(prologue);
        let temp = mac(&h.chain, &[psk]);
        h.chain = mac(&temp, &[&[1]]);
        let hashed = mac(&temp, &[&h.chain, &[2]]);
        let key = mac(&temp, &[&hashed, &[3]]);
        h.mix_hash(&hashed);
        h.cipher = Some(Cipher::new(&key));
        h
    }

    fn mix_hash(&mut self, data: &[u8]) {
        let mut c = digest::Context::new(&digest::SHA256);
        c.update(&self.hash);
        c.update(data);
        self.hash = c.finish().as_ref().try_into().expect("32 bytes");
    }

    fn expand(&self, data: &[u8]) -> ([u8; 32], [u8; 32]) {
        let temp = mac(&self.chain, &[data]);
        let first = mac(&temp, &[&[1]]);
        (first, mac(&temp, &[&first, &[2]]))
    }

    fn mix_key(&mut self, data: &[u8]) {
        let (chain, key) = self.expand(data);
        self.chain = chain;
        self.cipher = Some(Cipher::new(&key));
    }

    fn public(&mut self, key: &[u8; 32]) {
        self.mix_hash(key);
        // Only because of the psk: otherwise two handshakes could use the same key.
        self.mix_key(key);
    }

    /// The secret of both, once each side has the key of the other.
    fn agree(&mut self) -> io::Result<()> {
        let Some(theirs) = self.theirs else { return Ok(()) };
        let Some(mine) = self.mine.take() else { return Ok(()) };
        let theirs = agreement::UnparsedPublicKey::new(&agreement::X25519, theirs);
        let shared: [u8; 32] = agreement::agree_ephemeral(mine, &theirs, |s| s.try_into().expect("32 bytes"))
            .map_err(|_| broken("bad key"))?;
        self.mix_key(&shared);
        Ok(())
    }

    /// Begins the next message. What [`Self::hash`] says from now on covers the keys of both sides, if it is the second.
    pub fn begin(&mut self) -> io::Result<Vec<u8>> {
        let bad = |_| broken("no key");
        let mine =
            agreement::EphemeralPrivateKey::generate(&agreement::X25519, &rand::SystemRandom::new()).map_err(bad)?;
        let public: [u8; 32] = mine.compute_public_key().map_err(bad)?.as_ref().try_into().expect("32 bytes");
        self.mine = Some(mine);
        self.public(&public);
        self.agree()?;
        Ok(public.to_vec())
    }

    pub fn finish(&mut self, mut message: Vec<u8>, mut content: Vec<u8>) -> io::Result<Vec<u8>> {
        self.cipher.as_mut().expect("set at the start").seal(&self.hash, &mut content)?;
        self.mix_hash(&content);
        message.append(&mut content);
        Ok(message)
    }

    /// Reads a message. The hash is the one that the sender had before the content.
    pub fn read(&mut self, message: &[u8]) -> io::Result<([u8; 32], Vec<u8>)> {
        let (key, content) = message.split_first_chunk::<32>().ok_or_else(|| broken("short"))?;
        self.theirs = Some(*key);
        self.public(key);
        self.agree()?;
        let (before, mut text) = (self.hash, content.to_vec());
        self.cipher.as_mut().expect("set at the start").open(&before, &mut text)?;
        self.mix_hash(content);
        Ok((before, text))
    }

    pub fn hash(&self) -> [u8; 32] {
        self.hash
    }

    /// For what the one who began sends, and for what the other one sends.
    pub fn split(self) -> (Cipher, Cipher) {
        let (a, b) = self.expand(&[]);
        (Cipher::new(&a), Cipher::new(&b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snow(psk: &[u8; 32]) -> snow::Builder<'_> {
        snow::Builder::new(std::str::from_utf8(NAME).unwrap().parse().unwrap())
            .prologue(b"p")
            .unwrap()
            .psk(0, psk)
            .unwrap()
    }

    #[test]
    fn it_is_the_handshake_of_that_name() {
        let psk = [7; 32];
        for we_begin in [true, false] {
            let mut ours = Handshake::new(&psk, b"p");
            let mut buf = [0; 200];
            let mut text = [0; 200];
            let mut theirs =
                if we_begin { snow(&psk).build_responder() } else { snow(&psk).build_initiator() }.unwrap();
            let they_write =
                |theirs: &mut snow::HandshakeState, buf: &mut [u8]| theirs.write_message(b"hi", buf).unwrap();
            if !we_begin {
                let n = they_write(&mut theirs, &mut buf);
                assert_eq!(ours.read(&buf[..n]).unwrap().1, b"hi");
            }
            let begun = ours.begin().unwrap();
            let message = ours.finish(begun, b"hello".to_vec()).unwrap();
            let n = theirs.read_message(&message, &mut text).unwrap();
            assert_eq!(&text[..n], b"hello");
            if we_begin {
                let n = they_write(&mut theirs, &mut buf);
                assert_eq!(ours.read(&buf[..n]).unwrap().1, b"hi");
            }
            assert_eq!(ours.hash(), theirs.get_handshake_hash());
            let (a, b) = ours.split();
            let (mut send, mut get) = if we_begin { (a, b) } else { (b, a) };
            let mut theirs = theirs.into_transport_mode().unwrap();
            for round in 0..3u8 {
                let mut sealed = vec![round; 50];
                send.seal(&[], &mut sealed).unwrap();
                let n = theirs.read_message(&sealed, &mut text).unwrap();
                assert_eq!(text[..n], [round; 50]);
                let n = theirs.write_message(&[round; 9], &mut buf).unwrap();
                let mut sealed = buf[..n].to_vec();
                get.open(&[], &mut sealed).unwrap();
                assert_eq!(sealed, [round; 9]);
            }
        }
    }

    #[test]
    fn another_token_and_a_changed_byte_are_refused() {
        let (mut a, mut b) = (Handshake::new(&[1; 32], b""), Handshake::new(&[2; 32], b""));
        let begun = a.begin().unwrap();
        let message = a.finish(begun, vec![1]).unwrap();
        assert!(b.read(&message).is_err());
        for i in 0..message.len() {
            let mut bad = message.clone();
            bad[i] ^= 1;
            assert!(Handshake::new(&[1; 32], b"").read(&bad).is_err(), "byte {i}");
            assert!(Handshake::new(&[1; 32], b"").read(&message[..i]).is_err());
        }
        assert!(Handshake::new(&[1; 32], b"").read(&message).is_ok());
    }
}
