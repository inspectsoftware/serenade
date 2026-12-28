use std::fmt;

use serde::{Deserialize, Serialize};
use url::Url;

const HIDDEN: &str = "***";

#[derive(Clone, PartialEq, Eq)]
pub struct Token(String);

impl Token {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(HIDDEN)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct SecretUrl(Url);

impl SecretUrl {
    pub fn new(url: Url) -> Self {
        Self(url)
    }

    pub fn expose(&self) -> &Url {
        &self.0
    }
}

impl fmt::Debug for SecretUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(HIDDEN)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cookie {
    pub name: String,
    #[serde(with = "exposed")]
    pub value: Token,
    pub domain: String,
    pub path: String,
}

mod exposed {
    use serde::{Deserialize, Deserializer, Serializer};

    use super::Token;

    pub fn serialize<S: Serializer>(token: &Token, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(token.expose())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Token, D::Error> {
        String::deserialize(deserializer).map(Token::new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_output_hides_the_values() {
        let cookie = Cookie {
            name: "SAPISID".into(),
            value: Token::new("planted-secret"),
            domain: ".youtube.com".into(),
            path: "/".into(),
        };
        let url = SecretUrl::new(
            "https://a.googlevideo.com/?ip=planted-secret"
                .parse()
                .unwrap(),
        );
        let shown = format!("{cookie:?} {url:?}");
        assert!(!shown.contains("planted-secret"), "{shown}");
        assert!(shown.contains("SAPISID"));
    }
}
