//! The sealed record in the meeting place: who the host is and where to reach it.
use crate::keys::{cipher, random};
use crate::noise::{broken, TAG};
use ring::aead::{Aad, Nonce};
use std::io;

const VERSION: u8 = 1;
/// Always the same, so that the length says nothing. With signature and key it fits into the 1000 bytes of the DHT.
const FULL: usize = 768;
pub(crate) const SIZE: usize = 12 + FULL + TAG;
/// Longest text that names a member.
pub(crate) const NAME: usize = 64;
/// Left for the address with the longest name: version, key and two lengths are in front.
#[cfg(all(test, feature = "net"))]
pub(crate) const ROOM: usize = FULL - 1 - 32 - 2 - 2 - NAME;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Record {
    pub key: [u8; 32],
    pub member: String,
    /// What the transport made of it. Only the transport looks inside.
    pub address: Vec<u8>,
}

impl Record {
    pub fn seal(&self, key: &[u8; 32]) -> io::Result<Vec<u8>> {
        let mut text = vec![VERSION];
        text.extend(self.key);
        put(&mut text, self.member.as_bytes())?;
        put(&mut text, &self.address)?;
        if text.len() > FULL {
            return Err(broken("the address is too long"));
        }
        text.resize(FULL, 0);
        let nonce = random::<12>();
        cipher(key)
            .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut text)
            .map_err(|_| broken("too long"))?;
        Ok([&nonce[..], &text].concat())
    }

    pub fn open(key: &[u8; 32], sealed: &[u8]) -> Option<Self> {
        if sealed.len() != SIZE {
            return None;
        }
        let (nonce, text) = sealed.split_first_chunk::<12>()?;
        let mut text = text.to_vec();
        let text = cipher(key).open_in_place(Nonce::assume_unique_for_key(*nonce), Aad::empty(), &mut text).ok()?;
        let (version, rest) = text.split_first()?;
        if *version != VERSION {
            return None;
        }
        let (key, mut rest) = rest.split_first_chunk::<32>()?;
        let member = String::from_utf8(take(&mut rest)?.to_vec()).ok().filter(|m| m.len() <= NAME)?;
        Some(Self { key: *key, member, address: take(&mut rest)?.to_vec() })
    }
}

pub(crate) fn put(to: &mut Vec<u8>, what: &[u8]) -> io::Result<()> {
    to.extend(u16::try_from(what.len()).map_err(|_| broken("too long"))?.to_be_bytes());
    to.extend(what);
    Ok(())
}

pub(crate) fn take<'a>(from: &mut &'a [u8]) -> Option<&'a [u8]> {
    let (len, rest) = from.split_first_chunk::<2>()?;
    let (what, rest) = rest.split_at_checked(u16::from_be_bytes(*len).into())?;
    *from = rest;
    Some(what)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_says_nothing_to_others() {
        let r = Record { key: [3; 32], member: "someone".into(), address: vec![9; 300] };
        let a = r.seal(&[1; 32]).unwrap();
        assert_eq!(a.len(), SIZE);
        assert_ne!(a, r.seal(&[1; 32]).unwrap());
        assert_eq!(Record::open(&[1; 32], &a), Some(r.clone()));
        assert_eq!(Record::open(&[2; 32], &a), None);
        for i in 0..a.len() {
            let mut bad = a.clone();
            bad[i] ^= 128;
            assert_eq!(Record::open(&[1; 32], &bad), None);
            assert_eq!(Record::open(&[1; 32], &a[..i]), None);
        }
        assert!(Record { address: vec![0; 800], ..r }.seal(&[1; 32]).is_err());
    }

    #[test]
    fn a_member_of_the_jam_cannot_break_it_with_a_sealed_one() {
        let sealed = |mut text: Vec<u8>| {
            text.resize(FULL, 255);
            cipher(&[1; 32])
                .seal_in_place_append_tag(Nonce::assume_unique_for_key([0; 12]), Aad::empty(), &mut text)
                .unwrap();
            [&[0; 12][..], &text].concat()
        };
        assert_eq!(Record::open(&[1; 32], &sealed(vec![])), None);
        assert_eq!(Record::open(&[1; 32], &sealed(vec![VERSION])), None);
        assert_eq!(
            Record::open(&[1; 32], &sealed([&[VERSION; 33][..], &[0, 200], &[b'a'; 200], &[0, 0]].concat())),
            None
        );
        assert_eq!(Record::open(&[1; 32], &sealed([&[VERSION; 33][..], &[0, 1, 200, 0, 0]].concat())), None);
        assert!(Record::open(&[1; 32], &sealed([&[VERSION; 33][..], &[0, 1, b'a', 0, 0]].concat())).is_some());
    }

    #[test]
    fn no_sealed_text_breaks_it() {
        let mut dice = crate::dice(0x6a61_6d01);
        let good = Record { key: [3; 32], member: "someone".into(), address: vec![9; 300] }.seal(&[1; 32]).unwrap();
        let (nonce, text) = good.split_first_chunk::<12>().unwrap();
        let mut text = text.to_vec();
        let nonce = || Nonce::assume_unique_for_key(*nonce);
        let plain = cipher(&[1; 32]).open_in_place(nonce(), Aad::empty(), &mut text).unwrap().to_vec();
        let mut opened = 0;
        for _ in 0..20_000 {
            let mut text = plain.clone();
            for _ in 0..1 + dice(6) {
                // Mostly where the lengths are.
                let at = if dice(2) == 0 { 30 + dice(16) } else { dice(text.len()) };
                text[at] = dice(256) as u8;
            }
            cipher(&[1; 32]).seal_in_place_append_tag(nonce(), Aad::empty(), &mut text).unwrap();
            let Some(r) = Record::open(&[1; 32], &[&good[..12], &text].concat()) else { continue };
            assert!(r.member.len() <= NAME && r.address.len() < FULL);
            opened += 1;
        }
        assert!(opened > 1000, "{opened}");
    }
}
