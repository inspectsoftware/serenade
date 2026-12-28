use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct VideoId(String);

impl VideoId {
    pub fn parse(text: &str) -> Option<Self> {
        let valid = text.len() == 11
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        valid.then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for VideoId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_eleven_safe_characters_are_an_id() {
        assert!(VideoId::parse("gAjR4_CbPpQ").is_some());
        assert!(VideoId::parse("-_abcDEF123").is_some());
        for bad in [
            "",
            "gAjR4_CbPp",
            "gAjR4_CbPpQQ",
            "gAjR4 CbPpQ",
            "gAjR4&CbPpQ",
            "gAjR4ÄbPpQ",
        ] {
            assert!(VideoId::parse(bad).is_none(), "{bad}");
        }
    }
}
