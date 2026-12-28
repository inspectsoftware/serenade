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

    pub(crate) fn have_signed_fixes(&self, bytes: &[u8], signature: &Signature) -> bool {
        let mut keys = [&self.fixes, &self.spare].into_iter().flatten();
        keys.any(|key| key.verify(bytes, signature, false).is_ok())
    }

    pub(crate) fn can_check_fixes(&self) -> bool {
        self.fixes.is_some() || self.spare.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_keys_are_readable_and_a_missing_key_is_none() {
        let _ = Keys::built_in();
        let none = Keys::read("", "\r\n", " ").unwrap();
        assert!(!none.can_check_fixes() && none.release.is_none());
        assert!(Keys::read("untrusted comment: x\nabc", "", "").is_err());
    }
}
