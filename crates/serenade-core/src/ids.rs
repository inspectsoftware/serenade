use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct VideoId(String);

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PageId(String);

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PlaylistId(String);

impl VideoId {
    pub fn parse(text: &str) -> Option<Self> {
        (text.len() == 11 && is_plain(text)).then(|| Self(text.to_owned()))
    }

    pub fn radio(&self) -> PlaylistId {
        PlaylistId(format!("RDAMVM{}", self.0))
    }
}

impl PageId {
    pub fn parse(text: &str) -> Option<Self> {
        (!text.is_empty() && is_plain(text)).then(|| Self(text.to_owned()))
    }

    pub fn fixed(name: &'static str) -> Self {
        Self(name.to_owned())
    }

    pub fn episode(&self) -> Option<VideoId> {
        self.0.strip_prefix("MPED").and_then(VideoId::parse)
    }

    pub fn playlist(&self) -> Option<PlaylistId> {
        self.0.strip_prefix("VL").and_then(PlaylistId::parse)
    }

    /// The page that everybody sees, for that of an artist in somebody's library.
    pub fn of_everybody(&self) -> Self {
        let id = &self.0;
        Self(id.strip_prefix("MPLA").unwrap_or(id).to_owned())
    }

    pub fn is_artist(&self) -> bool {
        self.of_everybody().0.starts_with("UC")
    }

    pub fn is_album(&self) -> bool {
        self.0.starts_with("MPREb_")
    }
}

impl PlaylistId {
    pub fn parse(text: &str) -> Option<Self> {
        let bare = text.strip_prefix("VL").unwrap_or(text);
        (!bare.is_empty() && is_plain(bare)).then(|| Self(bare.to_owned()))
    }

    pub fn page(&self) -> PageId {
        PageId(format!("VL{}", self.0))
    }

    pub fn radio(&self) -> Self {
        Self(format!("RDAMPL{}", self.0))
    }
}

fn is_plain(text: &str) -> bool {
    text.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

macro_rules! readable {
    ($($id:ty),*) => {$(
        impl $id {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $id {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    )*};
}

readable!(VideoId, PageId, PlaylistId);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_eleven_safe_characters_are_a_video() {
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

    #[test]
    fn a_playlist_keeps_its_bare_id() {
        let playlist = PlaylistId::parse("VLPL4fGSI1p").unwrap();
        assert_eq!(playlist.as_str(), "PL4fGSI1p");
        assert_eq!(playlist.page().as_str(), "VLPL4fGSI1p");
        assert_eq!(playlist.radio().as_str(), "RDAMPLPL4fGSI1p");
        assert!(PlaylistId::parse("VL").is_none());
        assert!(PlaylistId::parse("PL/../x").is_none());
    }

    #[test]
    fn an_episode_page_names_its_episode() {
        let episode = |id| PageId::parse(id).unwrap().episode();
        assert_eq!(episode("MPEDGqPGXG5TlZw"), VideoId::parse("GqPGXG5TlZw"));
        assert!(episode("MPEDGqPG").is_none());
        assert!(episode("MPREb_7ltM34kr0mH").is_none());
    }

    #[test]
    fn a_song_starts_its_own_radio() {
        let song = VideoId::parse("gAjR4_CbPpQ").unwrap();
        assert_eq!(song.radio().as_str(), "RDAMVMgAjR4_CbPpQ");
    }
}
