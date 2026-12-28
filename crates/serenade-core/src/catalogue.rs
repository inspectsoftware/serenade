use std::time::Duration;

use serde::{Deserialize, Serialize};
use url::Url;

use crate::{
    PageId, PlaylistId, VideoId,
    account::{Marks, Tie},
};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PageLink {
    pub id: PageId,
    pub params: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    pub name: String,
    pub page: Option<PageId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cover(Url);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SongKind {
    Song,
    Video,
    Episode,
    Upload,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Song {
    pub id: VideoId,
    pub title: String,
    pub artists: Vec<Named>,
    pub album: Option<Named>,
    pub duration: Option<Duration>,
    pub cover: Option<Cover>,
    pub kind: SongKind,
    pub explicit: bool,
    pub playable: bool,
    pub note: Option<String>,
    pub counterpart: Option<VideoId>,
    #[serde(default, skip_serializing_if = "Marks::is_empty")]
    pub marks: Marks,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CollectionKind {
    Album,
    Artist,
    Playlist,
    Podcast,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collection {
    pub kind: CollectionKind,
    pub link: PageLink,
    pub title: String,
    pub note: Option<String>,
    pub cover: Option<Cover>,
    pub explicit: bool,
    pub plays: Option<PlaylistId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tie: Option<Tie>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Category {
    pub title: String,
    pub link: PageLink,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Item {
    Song(Song),
    Collection(Collection),
    Category(Category),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shelf {
    pub title: Option<String>,
    pub more: Option<PageLink>,
    pub items: Vec<Item>,
    pub next: Option<Continuation>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    pub title: String,
    pub by: Vec<Named>,
    pub notes: Vec<String>,
    pub description: Option<String>,
    pub cover: Option<Cover>,
    pub explicit: bool,
    pub plays: Option<PlaylistId>,
    pub radio: Option<PlaylistId>,
    #[serde(default)]
    pub tie: Option<Tie>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    pub header: Option<Header>,
    pub chips: Vec<Category>,
    pub countries: Vec<String>,
    pub shelves: Vec<Shelf>,
    pub next: Option<Continuation>,
    pub skipped: Vec<String>,
}

/// All songs of an album or a playlist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listing {
    pub about: Collection,
    pub songs: Vec<Song>,
    /// How many more songs YouTube counts than it shows. Nothing if some may have been left out.
    pub hidden: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub corrected: Option<String>,
    pub best: Option<Item>,
    pub shelves: Vec<Shelf>,
    pub next: Option<Continuation>,
    pub skipped: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suggestions {
    pub texts: Vec<String>,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpNext {
    pub songs: Vec<Song>,
    pub current: usize,
    pub next: Option<Continuation>,
    pub lyrics: Option<PageId>,
    pub related: Option<PageId>,
    pub skipped: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Continuation(pub String);

const SMALL_STILL: u32 = 180;

impl Header {
    pub fn as_collection(&self, page: &PageLink) -> Collection {
        let id = page.id.as_str();
        let kind = match &self.tie {
            Some(Tie::Following { .. }) => CollectionKind::Artist,
            _ if page.id.is_album() => CollectionKind::Album,
            _ if id.starts_with("MPSP") => CollectionKind::Podcast,
            _ => CollectionKind::Playlist,
        };
        Collection {
            kind,
            link: page.clone(),
            title: self.title.clone(),
            note: None,
            cover: self.cover.clone(),
            explicit: self.explicit,
            plays: self.plays.clone(),
            tie: self.tie.clone(),
        }
    }
}

impl Cover {
    pub fn new(url: Url) -> Self {
        Self(url)
    }

    pub fn sized(&self, pixels: u32) -> Url {
        if pixels <= SMALL_STILL
            && let Some(small) = self.still("mqdefault.jpg")
        {
            return small;
        }
        let mut url = self.0.clone();
        if let Some((picture, options)) = self.0.path().rsplit_once('=')
            && options.starts_with(['w', 's'])
        {
            url.set_path(&format!("{picture}=w{pixels}-h{pixels}-l90-rj"));
        }
        url
    }

    pub fn always_there(&self) -> Option<Url> {
        self.still("hqdefault.jpg")
    }

    fn still(&self, name: &str) -> Option<Url> {
        if self.0.host_str() != Some("i.ytimg.com") {
            return None;
        }
        let (folder, _) = self.0.path().rsplit_once('/')?;
        let mut url = self.0.clone();
        url.set_path(&format!("{folder}/{name}"));
        url.set_query(None);
        Some(url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sized(url: &str) -> String {
        Cover::new(url.parse().unwrap()).sized(544).into()
    }

    #[test]
    fn google_covers_come_in_any_size() {
        let wanted = "https://lh3.googleusercontent.com/abc-DEF=w544-h544-l90-rj";
        assert_eq!(
            sized("https://lh3.googleusercontent.com/abc-DEF=w60-h60-l90-rj"),
            wanted
        );
        assert_eq!(
            sized("https://lh3.googleusercontent.com/abc-DEF=s192"),
            wanted
        );
    }

    #[test]
    fn video_pictures_keep_their_address() {
        let url = "https://i.ytimg.com/vi/gAjR4_CbPpQ/hqdefault.jpg?sqp=a%3D%3D&rs=b";
        assert_eq!(sized(url), url);
    }

    #[test]
    fn small_video_pictures_need_little_data() {
        let cover = Cover::new("https://i.ytimg.com/vi/a/hq720.jpg?sqp=b".parse().unwrap());
        let small = cover.sized(128);
        assert_eq!(small.as_str(), "https://i.ytimg.com/vi/a/mqdefault.jpg");
        let spare = cover.always_there().unwrap();
        assert_eq!(spare.as_str(), "https://i.ytimg.com/vi/a/hqdefault.jpg");
    }
}
