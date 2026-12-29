use std::{
    io,
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use minisign_verify::Signature;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serenade_net::{Call, Net, NetError};
use serenade_store::whole_file;
use url::Url;

use crate::keys::Signers;

const LARGEST: usize = 1 << 20;
const DAY: Duration = Duration::from_hours(24);
const SHORTEST_WAIT: Duration = Duration::from_mins(30);
const ACCEPTED: &str = "accepted.json";
const CHECKED: &str = "checked.json";

/// Why a published file is looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    NewDay,
    Trouble,
    /// A person waits for the answer.
    Asked,
}

/// A signed file on GitHub and the last good copy of it on this computer.
pub(crate) struct Published {
    pub net: Net,
    pub shelf: Shelf,
    pub address: Url,
}

/// The folder that keeps what was fetched.
pub(crate) struct Shelf(pub PathBuf);

#[derive(Serialize, Deserialize)]
pub(crate) struct Signed {
    text: String,
    signature: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Checked {
    tried_at: u64,
    answered_at: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    #[error("it was checked a moment ago")]
    NotYet,
    #[error(transparent)]
    Net(#[from] NetError),
    #[error("nothing can be stored: {0}")]
    Folder(#[from] io::Error),
}

impl Shelf {
    pub fn kept(&self) -> Option<Signed> {
        self.read(ACCEPTED)
    }

    pub fn keep(&self, good: &Signed) -> io::Result<()> {
        self.write(ACCEPTED, good)
    }

    pub fn read<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        let bytes = whole_file::read(&self.0.join(name)).ok()??;
        serde_json::from_slice(&bytes).ok()
    }

    pub fn write(&self, name: &str, content: &impl Serialize) -> io::Result<()> {
        let bytes = serde_json::to_vec(content)?;
        whole_file::write(&self.0.join(name), &bytes)
    }
}

impl Published {
    pub async fn fetch(&self, cause: Cause, now: SystemTime) -> Result<Signed, FetchError> {
        let now = now.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let mut checked: Checked = self.shelf.read(CHECKED).unwrap_or_default();
        if !checked.is_due(cause, now) {
            return Err(FetchError::NotYet);
        }
        checked.tried_at = now;
        self.shelf.write(CHECKED, &checked)?;
        let mut signature = self.address.clone();
        signature.set_path(&format!("{}.minisig", signature.path()));
        let found = Signed {
            text: self.text(self.address.clone()).await?,
            signature: self.text(signature).await?,
        };
        checked.answered_at = now;
        self.shelf.write(CHECKED, &checked)?;
        Ok(found)
    }

    async fn text(&self, address: Url) -> Result<String, NetError> {
        let call = Call::get(address).at_most(LARGEST).only_once();
        Ok(self.net.send(call).await?.text()?.to_owned())
    }
}

impl Signed {
    pub fn text(&self) -> &str {
        &self.text
    }

    /// What the text is by the word of one of the signers. `None`: none of them signed it.
    pub fn signed_as(&self, signers: Signers<'_>) -> Option<String> {
        let signature = Signature::decode(&self.signature).ok()?;
        signers
            .have_signed(self.text.as_bytes(), &signature)
            .then(|| signature.trusted_comment().to_owned())
    }
}

impl Checked {
    fn is_due(&self, cause: Cause, now: u64) -> bool {
        let has_passed = |since: u64, wait: Duration| {
            let passed = now.checked_sub(since);
            passed.is_none_or(|passed| passed >= wait.as_secs())
        };
        let may_try_again = has_passed(self.tried_at, SHORTEST_WAIT);
        match cause {
            Cause::NewDay => may_try_again && has_passed(self.answered_at, DAY),
            Cause::Trouble => may_try_again,
            Cause::Asked => true,
        }
    }
}

/// What the maintainer signs a file as, so that no signature fits another purpose.
pub(crate) fn purpose(what: &str) -> String {
    format!("Serenade {what}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_happen_daily_or_after_trouble_but_never_in_a_row() {
        let (hour, day) = (3_600, 86_400);
        let is_due = |tried_at, answered_at, cause, now| {
            Checked {
                tried_at,
                answered_at,
            }
            .is_due(cause, now)
        };
        let now = 100 * day;
        assert!(is_due(0, 0, Cause::NewDay, now));
        assert!(!is_due(now - hour, now - hour, Cause::NewDay, now));
        assert!(is_due(now - hour, now - hour, Cause::Trouble, now));
        assert!(is_due(now - hour, now - 2 * day, Cause::NewDay, now));
        assert!(!is_due(now - 60, now - 2 * day, Cause::Trouble, now));
        assert!(is_due(now - 60, now - 60, Cause::Asked, now));
        assert!(is_due(now + day, now + day, Cause::NewDay, now));
    }
}
