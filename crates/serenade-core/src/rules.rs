use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use url::Url;

use crate::{
    VideoId,
    account::Tier,
    provider::Quality,
    stream::{Form, WayId},
};

const SCHEMA: u32 = 1;
pub const CATALOGUE_CLIENT: &str = "web_remix";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rules {
    pub schema: u32,
    pub serial: u64,
    pub issued_at: String,
    pub min_app: String,
    pub clients: BTreeMap<String, Client>,
    pub order: Order,
    pub tier_song: VideoId,
    pub itags: Itags,
    pub lyrics_client: LyricsClient,
    pub solver: SolverFiles,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Client {
    pub name: String,
    pub id: u32,
    pub version: String,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub context: Map<String, Value>,
    pub needs_account: bool,
    pub needs_solver: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    pub guest: Vec<String>,
    pub free: Vec<String>,
    pub premium: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Itags {
    pub high: Vec<u16>,
    pub normal: Vec<u16>,
    pub low: Vec<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricsClient {
    pub name: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SolverFiles {
    pub version: String,
    pub files: Vec<SolverFile>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SolverFile {
    pub name: String,
    pub url: Url,
    pub sha256: String,
}

#[derive(Debug, thiserror::Error)]
pub enum RulesError {
    #[error("the rules cannot be read: {0}")]
    Unreadable(#[from] serde_json::Error),
    #[error("the rules have format {0}, this version reads format {SCHEMA}")]
    OtherSchema(u32),
    #[error("the rules need Serenade {0}")]
    NeedsNewerApp(String),
    #[error("the rules are not usable: {0}")]
    Unusable(String),
}

impl Rules {
    pub fn built_in() -> Self {
        Self::read(include_bytes!("../../../rules/rules.json"))
            .expect("the built-in rules are tested")
    }

    pub fn read(bytes: &[u8]) -> Result<Self, RulesError> {
        #[derive(Deserialize)]
        struct Head {
            schema: u32,
            min_app: String,
        }
        let head: Head = serde_json::from_slice(bytes)?;
        if head.schema != SCHEMA {
            return Err(RulesError::OtherSchema(head.schema));
        }
        let (needed, own) = (version(&head.min_app), version(env!("CARGO_PKG_VERSION")));
        if needed.is_none() || needed > own {
            return Err(RulesError::NeedsNewerApp(head.min_app));
        }
        let rules: Self = serde_json::from_slice(bytes)?;
        rules.check()?;
        Ok(rules)
    }

    pub fn guest_order(&self) -> Vec<WayId> {
        ways(&self.order.guest)
    }

    pub fn order_for(&self, account: Option<Tier>) -> Vec<WayId> {
        ways(match account {
            None => &self.order.guest,
            Some(Tier::Free) => &self.order.free,
            Some(Tier::Premium) => &self.order.premium,
        })
    }

    pub fn needs_account(&self, way: &WayId) -> bool {
        match way {
            WayId::Client { name, .. } => self.client(name).is_some_and(|it| it.needs_account),
            WayId::Store | WayId::Official => false,
        }
    }

    pub fn is_premium_only(&self, itag: u16) -> bool {
        self.itags.high.contains(&itag) && !self.itags.normal.contains(&itag)
    }

    pub fn client(&self, name: &str) -> Option<&Client> {
        self.clients.get(name)
    }

    pub fn catalogue_client(&self) -> &Client {
        &self.clients[CATALOGUE_CLIENT]
    }

    pub fn guest_client(&self) -> &Client {
        let first = self.guest_order().into_iter().find_map(|way| match way {
            WayId::Client { name, .. } => self.clients.get(name.as_ref()),
            WayId::Store | WayId::Official => None,
        });
        first.unwrap_or_else(|| self.catalogue_client())
    }

    pub fn itags(&self, quality: Quality) -> &[u16] {
        match quality {
            Quality::High => &self.itags.high,
            Quality::Normal => &self.itags.normal,
            Quality::Low => &self.itags.low,
        }
    }

    pub fn is_enough(&self, itag: u16, quality: Quality) -> bool {
        [Quality::Low, Quality::Normal, Quality::High]
            .iter()
            .filter(|better| **better >= quality)
            .any(|better| self.itags(*better).contains(&itag))
    }

    fn check(&self) -> Result<(), RulesError> {
        let unusable = |what: String| Err(RulesError::Unusable(what));
        if !self.clients.contains_key(CATALOGUE_CLIENT) {
            return unusable(format!("{CATALOGUE_CLIENT} is missing"));
        }
        let order = &self.order;
        for text in [&order.guest, &order.free, &order.premium]
            .into_iter()
            .flatten()
        {
            let way = text.parse::<WayId>();
            let known = match &way {
                Ok(WayId::Client { name, .. }) => self.clients.get(name.as_ref()),
                _ => None,
            };
            if known.is_none() {
                return unusable(format!("{text} is unknown"));
            }
        }
        let is_for_guests = |way: &WayId| match way {
            WayId::Client { name, form } => {
                let client = &self.clients[name.as_ref()];
                matches!(form, Form::File | Form::Hls)
                    && !client.needs_account
                    && !client.needs_solver
            }
            WayId::Store | WayId::Official => false,
        };
        let guest = self.guest_order();
        if guest.is_empty() || !guest.iter().all(is_for_guests) {
            return unusable("the guest order needs ways without an account".to_owned());
        }
        if [&self.itags.high, &self.itags.normal, &self.itags.low]
            .iter()
            .any(|itags| itags.is_empty())
        {
            return unusable("a quality has no formats".to_owned());
        }
        for file in &self.solver.files {
            let digits = file.sha256.bytes();
            if digits.len() != 64 || !digits.clone().all(|digit| digit.is_ascii_hexdigit()) {
                return unusable(format!("{} has no checksum", file.name));
            }
        }
        Ok(())
    }
}

fn ways(order: &[String]) -> Vec<WayId> {
    order.iter().filter_map(|way| way.parse().ok()).collect()
}

fn version(text: &str) -> Option<[u32; 3]> {
    let mut parts = text.split('.').map(|part| part.parse().ok());
    let version = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(version)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn changed(change: impl FnOnce(&mut Value)) -> Result<Rules, RulesError> {
        let mut rules = serde_json::to_value(Rules::built_in()).unwrap();
        change(&mut rules);
        Rules::read(rules.to_string().as_bytes())
    }

    #[test]
    fn the_built_in_rules_are_usable() {
        let rules = Rules::built_in();
        assert_eq!(rules.guest_client().name, "VISIONOS");
        assert!(rules.is_enough(251, Quality::Low) && !rules.is_enough(249, Quality::High));
    }

    #[test]
    fn unusable_rules_are_refused() {
        let bad: [fn(&mut Value); 8] = [
            |rules| rules["schema"] = json!(2),
            |rules| rules["min_app"] = json!("99.0.0"),
            |rules| rules["min_app"] = json!("soon"),
            |rules| rules["order"]["guest"] = json!([]),
            |rules| rules["order"]["guest"] = json!(["web_remix.high"]),
            |rules| rules["order"]["free"] = json!(["ghost.file"]),
            |rules| rules["itags"]["low"] = json!([]),
            |rules| {
                let file = json!({"name": "core", "url": "https://github.com/a", "sha256": "ff"});
                rules["solver"]["files"] = json!([file]);
            },
        ];
        for change in bad {
            assert!(changed(change).is_err());
        }
        assert!(Rules::read(b"<html>Hotel login</html>").is_err());
    }

    #[test]
    fn unknown_fields_do_not_matter() {
        assert!(changed(|rules| rules["later"] = json!({"a": 1})).is_ok());
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(version("1.10.0") > version("1.9.9"));
        assert_eq!(version("1.0"), None);
        assert_eq!(version("1.0.0.0"), None);
    }
}
