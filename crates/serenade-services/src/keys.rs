use minisign_verify::{PublicKey, Signature};

#[derive(Clone, Debug, Default)]
pub struct Keys {
    pub fixes: Option<PublicKey>,
    pub release: Option<PublicKey>,
    pub spare: Option<PublicKey>,
}

#[derive(Debug, thiserror::Error)]
#[error("a public key is broken: {0}")]
pub struct BrokenKey(#[from] minisign_verify::Error);

impl Keys {
    pub fn built_in() -> Self {
        Self::read(
            include_str!("../../../assets/keys/fixes.pub"),
            include_str!("../../../assets/keys/release.pub"),
            include_str!("../../../assets/keys/spare.pub"),
        )
        .expect("the built-in keys are tested")
    }

    pub fn read(fixes: &str, release: &str, spare: &str) -> Result<Self, BrokenKey> {
        let key = |text: &str| match text.trim() {
            "" => Ok(None),
            text => PublicKey::decode(text).map(Some),
        };
        Ok(Self {
            fixes: key(fixes)?,
            release: key(release)?,
            spare: key(spare)?,
        })
    }

    pub(crate) fn for_fixes(&self) -> Signers<'_> {
        Signers([self.fixes.as_ref(), self.spare.as_ref()])
    }

    pub(crate) fn for_releases(&self) -> Signers<'_> {
        Signers([self.release.as_ref(), self.spare.as_ref()])
    }
}

/// The keys that may sign for one purpose.
#[derive(Clone, Copy)]
pub(crate) struct Signers<'a>([Option<&'a PublicKey>; 2]);

impl Signers<'_> {
    pub fn can_check(self) -> bool {
        self.0.iter().any(Option::is_some)
    }

    pub fn have_signed(self, bytes: &[u8], signature: &Signature) -> bool {
        let mut keys = self.0.into_iter().flatten();
        keys.any(|key| key.verify(bytes, signature, false).is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_keys_are_readable_and_a_missing_key_is_none() {
        let _ = Keys::built_in();
        let none = Keys::read("", "\r\n", " ").unwrap();
        assert!(!none.for_fixes().can_check() && !none.for_releases().can_check());
        assert!(Keys::read("untrusted comment: x\nabc", "", "").is_err());
    }
}
