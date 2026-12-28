use serde::{Deserialize, Serialize};
use serenade_core::{
    PageId, PlaylistId,
    catalogue::{Collection, CollectionKind, PageLink, Song, SongKind},
};

const LIKED: &str = "LM";
const ENDLESS: &str = "RD";
const CURATED: &str = "RDCLAK";

/// What a song is saved for. A song stays on the PC until its last pin is gone.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Pin {
    pub kind: PinKind,
    pub id: String,
    /// The channel that has to listen to see this, for what is not public.
    pub account: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PinKind {
    Song,
    Album,
    Playlist,
    Episode,
}

impl Pin {
    pub fn of_song(song: &Song) -> Self {
        let kind = match song.kind {
            SongKind::Episode => PinKind::Episode,
            SongKind::Song | SongKind::Video | SongKind::Upload => PinKind::Song,
        };
        Self::new(kind, song.id.as_str())
    }

    /// Nothing for what has no end, such as an artist, a podcast or a radio.
    pub fn of_list(list: &Collection) -> Option<Self> {
        match list.kind {
            CollectionKind::Album => Some(Self::new(PinKind::Album, list.link.id.as_str())),
            CollectionKind::Playlist => {
                let id = list.link.id.playlist().or_else(|| list.plays.clone())?;
                let id = id.as_str();
                let has_end = !id.starts_with(ENDLESS) || id.starts_with(CURATED);
                has_end.then(|| Self::new(PinKind::Playlist, id))
            }
            CollectionKind::Artist | CollectionKind::Podcast => None,
        }
    }

    fn new(kind: PinKind, id: &str) -> Self {
        Self {
            kind,
            id: id.to_owned(),
            account: None,
        }
    }

    pub fn is_about_the_same(&self, other: &Self) -> bool {
        self.kind == other.kind && self.id == other.id
    }

    pub fn is_list(&self) -> bool {
        matches!(self.kind, PinKind::Album | PinKind::Playlist)
    }

    pub fn is_liked_songs(&self) -> bool {
        self.kind == PinKind::Playlist && self.id == LIKED
    }

    pub fn page(&self) -> Option<PageLink> {
        let id = match self.kind {
            PinKind::Album => PageId::parse(&self.id)?,
            PinKind::Playlist => PlaylistId::parse(&self.id)?.page(),
            PinKind::Song | PinKind::Episode => return None,
        };
        Some(PageLink { id, params: None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(kind: CollectionKind, page: &str) -> Collection {
        Collection {
            kind,
            link: PageLink {
                id: PageId::parse(page).unwrap(),
                params: None,
            },
            title: "A list".to_owned(),
            note: None,
            cover: None,
            explicit: false,
            plays: None,
            tie: None,
        }
    }

    #[test]
    fn only_lists_with_an_end_can_be_saved() {
        let pin = |kind, page| Pin::of_list(&list(kind, page));
        let album = pin(CollectionKind::Album, "MPREb_abcdefghijk").unwrap();
        assert_eq!(album.page().unwrap().id.as_str(), "MPREb_abcdefghijk");
        let playlist = pin(CollectionKind::Playlist, "VLPLabc").unwrap();
        assert_eq!((playlist.kind, &*playlist.id), (PinKind::Playlist, "PLabc"));
        assert_eq!(playlist.page().unwrap().id.as_str(), "VLPLabc");
        assert!(
            pin(CollectionKind::Playlist, "VLLM")
                .unwrap()
                .is_liked_songs()
        );
        assert!(pin(CollectionKind::Playlist, "VLRDCLAK5uy_abc").is_some());
        assert!(pin(CollectionKind::Playlist, "VLRDTMAKabc").is_none());
        assert!(pin(CollectionKind::Podcast, "MPSPPLabc").is_none());
        assert!(pin(CollectionKind::Artist, "UCabc").is_none());
    }
}
