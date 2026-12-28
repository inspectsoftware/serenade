use std::{
    io,
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use minisign_verify::Signature;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serenade_core::{
    brand,
    rules::{Rules, RulesError},
};
use serenade_net::{Call, Net, NetError};
use serenade_store::whole_file;
use url::Url;

use crate::Keys;

const LARGEST: usize = 1 << 20;
const DAY: Duration = Duration::from_hours(24);
const SHORTEST_WAIT: Duration = Duration::from_mins(30);
const ACCEPTED: &str = "accepted.json";
const CHECKED: &str = "checked.json";

pub struct Feed {
    net: Net,
    folder: PathBuf,
    keys: Keys,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    NewDay,
    Trouble,
}

#[derive(Debug, thiserror::Error)]
pub enum FeedError {
    #[error("it was checked a moment ago")]
    NotYet,
    #[error("this version has no key to check the rules with")]
    NoKey,
    #[error(transparent)]
    Net(#[from] NetError),
    #[error("the signature is wrong")]
    WronglySigned,
    #[error("rules {found} are not newer than {own}")]
    NotNewer { found: u64, own: u64 },
    #[error("the rules name the address {0}, which is not allowed")]
    UnknownHost(Url),
    #[error(transparent)]
    Rules(#[from] RulesError),
    #[error("the rules could not be stored: {0}")]
    Folder(#[from] io::Error),
}

#[derive(Serialize, Deserialize)]
struct Signed {
    rules: String,
    signature: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Checked {
    tried_at: u64,
    answered_at: u64,
}

impl Feed {
    pub fn new(net: Net, folder: PathBuf, keys: Keys) -> Self {
        Self { net, folder, keys }
    }

    pub fn best_known(&self) -> Rules {
        let built_in = Rules::built_in();
        match self.read::<Signed>(ACCEPTED).map(|kept| self.accept(&kept)) {
            Some(Ok(kept)) if kept.serial > built_in.serial => kept,
            Some(Err(error)) => {
                tracing::warn!(%error, "the stored rules are not used");
                built_in
            }
            _ => built_in,
        }
    }

    pub async fn look(&self, cause: Cause, now: SystemTime) -> Result<Rules, FeedError> {
        if !self.keys.can_check_fixes() {
            return Err(FeedError::NoKey);
        }
        let now = now.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let mut checked: Checked = self.read(CHECKED).unwrap_or_default();
        if !checked.is_due(cause, now) {
            return Err(FeedError::NotYet);
        }
        checked.tried_at = now;
        self.write(CHECKED, &checked)?;
        let found = Signed {
            rules: self.fetch(published("rules.json")).await?,
            signature: self.fetch(published("rules.json.minisig")).await?,
        };
        checked.answered_at = now;
        self.write(CHECKED, &checked)?;
        let rules = self.accept(&found)?;
        let own = self.best_known().serial;
        if rules.serial <= own {
            return Err(FeedError::NotNewer {
                found: rules.serial,
                own,
            });
        }
        self.write(ACCEPTED, &found)?;
        Ok(rules)
    }

    fn accept(&self, found: &Signed) -> Result<Rules, FeedError> {
        let signature =
            Signature::decode(&found.signature).map_err(|_| FeedError::WronglySigned)?;
        let bytes = found.rules.as_bytes();
        if !self.keys.have_signed_fixes(bytes, &signature) {
            return Err(FeedError::WronglySigned);
        }
        let rules = check(bytes)?;
        if signature.trusted_comment() != signed_as(&rules) {
            return Err(FeedError::WronglySigned);
        }
        Ok(rules)
    }

    async fn fetch(&self, url: Url) -> Result<String, NetError> {
        let call = Call::get(url).at_most(LARGEST).only_once();
        Ok(self.net.send(call).await?.text()?.to_owned())
    }

    fn read<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        let bytes = whole_file::read(&self.folder.join(name)).ok()??;
        serde_json::from_slice(&bytes).ok()
    }

    fn write(&self, name: &str, content: &impl Serialize) -> io::Result<()> {
        let bytes = serde_json::to_vec(content)?;
        whole_file::write(&self.folder.join(name), &bytes)
    }
}

impl Checked {
    fn is_due(&self, cause: Cause, now: u64) -> bool {
        let has_passed = |since: u64, wait: Duration| {
            let passed = now.checked_sub(since);
            passed.is_none_or(|passed| passed >= wait.as_secs())
        };
        has_passed(self.tried_at, SHORTEST_WAIT)
            && (cause == Cause::Trouble || has_passed(self.answered_at, DAY))
    }
}

pub fn check(bytes: &[u8]) -> Result<Rules, FeedError> {
    let rules = Rules::read(bytes)?;
    let unknown = rules
        .solver
        .files
        .iter()
        .find(|file| !serenade_net::allows(&file.url));
    match unknown {
        Some(file) => Err(FeedError::UnknownHost(file.url.clone())),
        None => Ok(rules),
    }
}

pub fn signed_as(rules: &Rules) -> String {
    format!("{} rules {}", brand::NAME, rules.serial)
}

fn published(file: &str) -> Url {
    let raw = brand::REPOSITORY.replace("//github.com/", "//raw.githubusercontent.com/");
    Url::parse(&format!("{raw}/rules/rules/{file}")).expect("the repository has an address")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_feed_is_a_file_of_the_repository() {
        assert_eq!(
            published("rules.json").as_str(),
            "https://raw.githubusercontent.com/inspectsoftware/serenade/rules/rules/rules.json"
        );
    }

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
        assert!(is_due(now + day, now + day, Cause::NewDay, now));
    }
}
