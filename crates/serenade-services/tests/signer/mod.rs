use minisign::{KeyAlgorithm, KeyPair};
use serenade_services::Keys;

/// Three keys like the maintainer's.
pub struct Signer {
    pub fixes: KeyPair,
    pub release: KeyPair,
    pub spare: KeyPair,
}

pub fn pair() -> KeyPair {
    KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap()
}

pub fn sign(pair: &KeyPair, text: &str, comment: &str) -> String {
    let signature = minisign::sign(None, &pair.sk, text.as_bytes(), Some(comment), None);
    signature.unwrap().into_string()
}

impl Signer {
    pub fn new() -> Self {
        Self {
            fixes: pair(),
            release: pair(),
            spare: pair(),
        }
    }

    pub fn keys(&self) -> Keys {
        let text = |pair: &KeyPair| pair.pk.to_box().unwrap().into_string();
        let [fixes, release, spare] = [&self.fixes, &self.release, &self.spare].map(text);
        Keys::read(&fixes, &release, &spare).unwrap()
    }
}
