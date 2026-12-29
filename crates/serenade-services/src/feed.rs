use std::{path::PathBuf, time::SystemTime};

use serenade_core::{
    brand,
    rules::{Rules, RulesError},
};
use serenade_net::Net;
use url::Url;

use crate::{
    Keys,
    signed::{Cause, FetchError, Published, Shelf, Signed, purpose},
};

pub struct Feed {
    file: Published,
    keys: Keys,
}

#[derive(Debug, thiserror::Error)]
pub enum FeedError {
    #[error("this version has no key to check the rules with")]
    NoKey,
    #[error(transparent)]
    NotFetched(#[from] FetchError),
    #[error("the signature is wrong")]
    WronglySigned,
    #[error("rules {found} are not newer than {own}")]
    NotNewer { found: u64, own: u64 },
    #[error("the rules name the address {0}, which is not allowed")]
    UnknownHost(Url),
    #[error(transparent)]
    Rules(#[from] RulesError),
}

impl Feed {
    pub fn new(net: Net, folder: PathBuf, keys: Keys) -> Self {
        let file = Published {
            net,
            shelf: Shelf(folder),
            address: address(),
        };
        Self { file, keys }
    }

    pub fn best_known(&self) -> Rules {
        let built_in = Rules::built_in();
        match self.file.shelf.kept().map(|kept| self.accept(&kept)) {
            Some(Ok(kept)) if kept.serial > built_in.serial => kept,
            Some(Err(error)) => {
                tracing::warn!(%error, "the stored rules are not used");
                built_in
            }
            _ => built_in,
        }
    }

    pub async fn look(&self, cause: Cause, now: SystemTime) -> Result<Rules, FeedError> {
        if !self.keys.for_fixes().can_check() {
            return Err(FeedError::NoKey);
        }
        let found = self.file.fetch(cause, now).await?;
        let rules = self.accept(&found)?;
        let own = self.best_known().serial;
        if rules.serial <= own {
            return Err(FeedError::NotNewer {
                found: rules.serial,
                own,
            });
        }
        self.file.shelf.keep(&found).map_err(FetchError::from)?;
        Ok(rules)
    }

    fn accept(&self, found: &Signed) -> Result<Rules, FeedError> {
        let named = found.signed_as(self.keys.for_fixes());
        let named = named.ok_or(FeedError::WronglySigned)?;
        let rules = check(found.text().as_bytes())?;
        if named != signed_as(&rules) {
            return Err(FeedError::WronglySigned);
        }
        Ok(rules)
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
    purpose(&format!("rules {}", rules.serial))
}

fn address() -> Url {
    let raw = brand::REPOSITORY.replace("//github.com/", "//raw.githubusercontent.com/");
    Url::parse(&format!("{raw}/rules/rules/rules.json")).expect("the repository has an address")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_feed_is_a_file_of_the_repository() {
        assert_eq!(
            address().as_str(),
            "https://raw.githubusercontent.com/inspectsoftware/serenade/rules/rules/rules.json"
        );
    }
}
