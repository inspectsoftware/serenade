use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::{
    VideoId,
    catalogue::{Song, SongKind},
    names,
};

const TOO_SHORT_TO_COUNT: Duration = Duration::from_secs(30);
const ALWAYS_ENOUGH: Duration = Duration::from_mins(4);

/// A website that collects what somebody listens to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ListenService {
    LastFm,
    ListenBrainz,
}

/// A song the way these websites name it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub id: VideoId,
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub length: Option<Duration>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Report {
    Listen {
        track: Track,
        /// In seconds since 1970.
        started_at: u64,
    },
    Love {
        track: Track,
        is_loved: bool,
    },
}

impl ListenService {
    pub const ALL: [Self; 2] = [Self::LastFm, Self::ListenBrainz];

    pub fn key(self) -> &'static str {
        match self {
            Self::LastFm => "last.fm",
            Self::ListenBrainz => "listenbrainz",
        }
    }
}

impl Track {
    /// Nothing for a podcast, and for a song without an artist.
    pub fn of(song: &Song, length: Option<Duration>) -> Option<Self> {
        let artist = song.artists.iter().find(|it| !it.name.trim().is_empty())?;
        let title = match song.kind {
            SongKind::Episode => return None,
            SongKind::Video => names::title(&song.title, &artist.name),
            SongKind::Song | SongKind::Upload => song.title.trim().to_owned(),
        };
        let names = song.artists.iter().map(|artist| artist.name.trim());
        (!title.is_empty()).then(|| Self {
            id: song.id.clone(),
            title,
            artists: names
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .collect(),
            album: song.album.as_ref().map(|album| album.name.clone()),
            length: length.or(song.duration),
        })
    }
}

/// How much of a song has to be heard until it counts as a listen, if it can count at all.
pub fn enough_of(length: Duration) -> Option<Duration> {
    (length > TOO_SHORT_TO_COUNT).then(|| ALWAYS_ENOUGH.min(length / 2))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{account::Marks, catalogue::Named};

    fn song(title: &str, artists: &[&str], kind: SongKind) -> Song {
        let named = |name: &&str| Named {
            name: (*name).to_owned(),
            page: None,
        };
        Song {
            id: VideoId::parse("gAjR4_CbPpQ").unwrap(),
            title: title.to_owned(),
            artists: artists.iter().map(named).collect(),
            album: None,
            duration: None,
            cover: None,
            kind,
            explicit: false,
            playable: true,
            note: None,
            counterpart: None,
            marks: Marks::default(),
        }
    }

    #[test]
    fn a_video_is_named_like_its_song() {
        let title = |title, kind| {
            Track::of(&song(title, &["Band"], kind), None)
                .unwrap()
                .title
        };
        assert_eq!(title("Band - One (Official Video)", SongKind::Video), "One");
        assert_eq!(
            title("One (Official Video)", SongKind::Song),
            "One (Official Video)"
        );
    }

    #[test]
    fn what_no_website_can_place_is_not_named() {
        assert_eq!(
            Track::of(&song("One", &["Host"], SongKind::Episode), None),
            None
        );
        assert_eq!(
            Track::of(&song("One", &["", " "], SongKind::Song), None),
            None
        );
        assert_eq!(Track::of(&song(" ", &["Band"], SongKind::Song), None), None);
        let track = Track::of(&song("One", &["Band", ""], SongKind::Upload), None).unwrap();
        assert_eq!(track.artists, ["Band"]);
    }

    #[test]
    fn half_a_song_or_four_minutes_are_enough() {
        let enough = |seconds| enough_of(Duration::from_secs(seconds)).map(|it| it.as_secs());
        assert_eq!(enough(30), None);
        assert_eq!(enough(40), Some(20));
        assert_eq!(enough(480), Some(240));
        assert_eq!(enough(7_200), Some(240));
    }
}
