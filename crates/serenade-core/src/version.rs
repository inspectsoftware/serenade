use std::{fmt, str::FromStr};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};

/// A rehearsal of an update builds two versions from the same source.
pub(crate) const REHEARSED: Option<&str> = if cfg!(feature = "test-update") {
    option_env!("SERENADE_VERSION")
} else {
    None
};
const NUMBER: &str = match REHEARSED {
    Some(number) => number,
    None => env!("CARGO_PKG_VERSION"),
};

/// The number of a release, such as 1.10.0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version([u32; 3]);

#[derive(Debug, thiserror::Error)]
#[error("{0:?} is not a version")]
pub struct NotAVersion(String);

impl Version {
    pub fn own() -> Self {
        NUMBER.parse().expect("the version of this app is tested")
    }
}

impl FromStr for Version {
    type Err = NotAVersion;

    fn from_str(text: &str) -> Result<Self, NotAVersion> {
        let parts: Option<Vec<u32>> = text.split('.').map(|part| part.parse().ok()).collect();
        let parts = parts.and_then(|parts| parts.try_into().ok());
        parts.map(Self).ok_or_else(|| NotAVersion(text.to_owned()))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

impl Serialize for Version {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Version {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Option<Version> {
        text.parse().ok()
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(read("1.10.0") > read("1.9.9"));
        for wrong in ["1.0", "1.0.0.0", "", "1.0.-1", "1.0.0-beta", "a.b.c"] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
        assert_eq!(Version::own().to_string(), env!("CARGO_PKG_VERSION"));
    }
}
