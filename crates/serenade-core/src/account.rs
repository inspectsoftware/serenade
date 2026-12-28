use serde::{Deserialize, Serialize};

use crate::{PageId, PlaylistId, VideoId, catalogue::Cover};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LoginId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AccountId(pub u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    #[default]
    Free,
    Premium,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Opinion {
    #[default]
    Neutral,
    Liked,
    Disliked,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Visibility {
    Public,
    Unlisted,
    #[default]
    Private,
}

/// One channel a Google sign-in can listen as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Channel {
    pub key: String,
    pub name: String,
    pub handle: Option<String>,
    pub picture: Option<Cover>,
    pub auth_user: u32,
    pub page_id: Option<String>,
    pub is_selected: bool,
}

/// What the signed-in account has to do with a song, as far as a page told it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Marks {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opinion: Option<Opinion>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub library: Option<LibraryMark>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playlist_entry: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history_entry: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryMark {
    pub is_kept: bool,
    pub adds: String,
    pub removes: String,
}

/// What the signed-in account can do with a page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tie {
    Saving {
        list: PlaylistId,
        is_saved: bool,
    },
    Following {
        channel: PageId,
        is_followed: bool,
    },
    Owning {
        list: PlaylistId,
        visibility: Option<Visibility>,
    },
}

/// A change that may wait for a connection; the last one for the same thing counts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Wish {
    Opinion {
        song: VideoId,
        opinion: Opinion,
    },
    Keep {
        song: VideoId,
        is_kept: bool,
        token: String,
    },
    Save {
        list: PlaylistId,
        is_saved: bool,
    },
    Follow {
        channel: PageId,
        is_followed: bool,
    },
}

impl Marks {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

impl LibraryMark {
    pub fn token(&self, is_kept: bool) -> &str {
        if is_kept { &self.adds } else { &self.removes }
    }
}

impl Wish {
    /// Two wishes with the same subject replace each other.
    pub fn subject(&self) -> (&'static str, &str) {
        match self {
            Self::Opinion { song, .. } => ("opinion", song.as_str()),
            Self::Keep { song, .. } => ("keep", song.as_str()),
            Self::Save { list, .. } => ("save", list.as_str()),
            Self::Follow { channel, .. } => ("follow", channel.as_str()),
        }
    }
}
