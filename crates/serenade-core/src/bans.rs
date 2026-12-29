use serde::{Deserialize, Serialize};

use crate::{
    VideoId,
    catalogue::{Named, Song},
};

/// A song or an artist that never comes up by itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ban {
    Song { id: VideoId, title: String },
    Artist(Named),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Bans(Vec<Ban>);

impl Ban {
    pub fn of_song(song: &Song) -> Self {
        Self::Song {
            id: song.id.clone(),
            title: song.title.clone(),
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Song { title, .. } => title,
            Self::Artist(artist) => &artist.name,
        }
    }

    pub fn forbids(&self, song: &Song) -> bool {
        match self {
            Self::Song { id, .. } => song.id == *id || song.counterpart.as_ref() == Some(id),
            Self::Artist(artist) => song.artists.iter().any(|by| is_same(by, artist)),
        }
    }

    fn is_about_the_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Song { id, .. }, Self::Song { id: other, .. }) => id == other,
            (Self::Artist(artist), Self::Artist(other)) => is_same(artist, other),
            _ => false,
        }
    }
}

impl Bans {
    pub fn add(&mut self, ban: Ban) {
        if !self.has(&ban) {
            self.0.push(ban);
        }
    }

    pub fn lift(&mut self, ban: &Ban) {
        self.0.retain(|known| !known.is_about_the_same(ban));
    }

    pub fn has(&self, ban: &Ban) -> bool {
        self.0.iter().any(|known| known.is_about_the_same(ban))
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &Ban> {
        self.0.iter()
    }

    pub fn forbid(&self, song: &Song) -> bool {
        self.0.iter().any(|ban| ban.forbids(song))
    }
}

fn is_same(one: &Named, other: &Named) -> bool {
    match (&one.page, &other.page) {
        (Some(one), Some(other)) => one.of_everybody() == other.of_everybody(),
        _ => one.name == other.name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        PageId,
        account::Marks,
        catalogue::{Song, SongKind},
    };

    fn artist(name: &str, page: Option<&str>) -> Named {
        Named {
            name: name.to_owned(),
            page: page.and_then(PageId::parse),
        }
    }

    fn song(id: &str, artists: Vec<Named>) -> Song {
        Song {
            id: VideoId::parse(id).unwrap(),
            title: id.to_owned(),
            artists,
            album: None,
            duration: None,
            cover: None,
            kind: SongKind::Song,
            explicit: false,
            playable: true,
            note: None,
            counterpart: None,
            marks: Marks::default(),
        }
    }

    #[test]
    fn an_artist_is_known_by_the_page_and_else_by_the_name() {
        const ONE: &str = "UCRr1xG_2WIDs18a6cIiCxeA";
        const OTHER: &str = "UCRr1xG_2WIDs18a6cIiCxeB";
        let mut bans = Bans::default();
        bans.add(Ban::Artist(artist("Some Band", Some(ONE))));
        let by = |artists| bans.forbid(&song("gAjR4_CbPpQ", artists));
        assert!(by(vec![
            artist("Guest", None),
            artist("some band", Some(ONE))
        ]));
        assert!(by(vec![artist("Some Band", None)]));
        let in_library = format!("MPLA{ONE}");
        assert!(by(vec![artist("Some Band", Some(&in_library))]));
        assert!(!by(vec![artist("Some Band", Some(OTHER))]));
        assert!(!by(Vec::new()));
    }

    #[test]
    fn a_song_is_banned_with_its_video_and_only_once() {
        let mut bans = Bans::default();
        let banned = song("gAjR4_CbPpQ", Vec::new());
        bans.add(Ban::of_song(&banned));
        bans.add(Ban::of_song(&banned));
        assert_eq!(bans.iter().len(), 1);
        let mut video = song("FGBhQbmPwH8", Vec::new());
        assert!(!bans.forbid(&video));
        video.counterpart = Some(banned.id.clone());
        assert!(bans.forbid(&video) && bans.forbid(&banned));
        bans.lift(&Ban::of_song(&banned));
        assert_eq!(bans, Bans::default());
    }
}
