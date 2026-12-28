use std::sync::Arc;

use aes_gcm::{
    Aes256Gcm, Key, KeyInit, Nonce,
    aead::{Aead, Payload},
};

pub const NONCE: usize = 12;
pub const OVERHEAD: usize = NONCE + 16;

#[derive(Clone)]
pub struct Seal(Arc<Aes256Gcm>);

#[derive(Debug, thiserror::Error)]
#[error("the data was changed or belongs elsewhere")]
pub struct Broken;

impl Seal {
    pub fn new(key: &[u8; 32]) -> Self {
        Self(Arc::new(Aes256Gcm::new(&Key::<Aes256Gcm>::from(*key))))
    }

    pub fn close(&self, plain: &[u8], place: &[u8]) -> Vec<u8> {
        let nonce: [u8; NONCE] = random();
        let payload = Payload {
            msg: plain,
            aad: place,
        };
        let secret = self
            .0
            .encrypt(&Nonce::from(nonce), payload)
            .expect("a piece is far below the limit of 64 GB");
        [&nonce[..], &secret].concat()
    }

    pub fn open(&self, closed: &[u8], place: &[u8]) -> Result<Vec<u8>, Broken> {
        let (nonce, secret) = closed.split_first_chunk::<NONCE>().ok_or(Broken)?;
        let payload = Payload {
            msg: secret,
            aad: place,
        };
        self.0
            .decrypt(&Nonce::from(*nonce), payload)
            .map_err(|_| Broken)
    }
}

pub fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("Windows always has random numbers");
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_same_key_and_place_open_the_data() {
        let seal = Seal::new(&[7; 32]);
        let closed = seal.close(b"a song", b"slot 1");
        assert_eq!(closed.len(), 6 + OVERHEAD);
        assert_eq!(seal.open(&closed, b"slot 1").unwrap(), b"a song");
        assert!(seal.open(&closed, b"slot 2").is_err());
        assert!(Seal::new(&[8; 32]).open(&closed, b"slot 1").is_err());
        assert!(seal.open(&closed[..20], b"slot 1").is_err());
        assert!(seal.open(b"short", b"slot 1").is_err());
        assert_ne!(closed, seal.close(b"a song", b"slot 1"));
    }
}
